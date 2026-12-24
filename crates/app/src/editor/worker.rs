use std::{
    collections::HashMap,
    io, iter,
    sync::{Arc, atomic::AtomicBool},
    thread,
};

use compose::{Composer, PixelArea, scaled_canvas};
use crossbeam_channel::{Receiver, Sender};
use document::{Document, Layer, LayerId, Point, Transform};
use pixels::{BufferError, PixelBuffer, Rgba8, Size};
use render::{GpuImage, Renderer};

use super::{
    background::{RemovalEvent, appearance},
    selection::Combine,
    tones::{Histogram, histogram, tonal_range},
};

/// Sizes that layers and canvases are composed at, relative to the canvas.
pub const PREVIEW_SCALES: [f32; 4] = [0.125, 0.25, 0.5, 1.0];
/// Canvases with fewer pixels than this are always composed as a whole.
const WHOLE_CANVAS_PIXELS: f32 = 2_000_000.0;
const OVERVIEW_PIXELS: f32 = 1_000_000.0;
pub const THUMBNAIL_SIDE: u32 = 56;

/// A composed part of the canvas.
#[derive(Debug)]
pub struct Preview {
    pub image: GpuImage,
    /// The same pixels, for picking colors.
    pub pixels: PixelBuffer,
    /// Size of the canvas it was made for.
    pub canvas: Size,
    /// Size of the whole canvas at the scale of this preview.
    pub scaled_canvas: Size,
    /// The part of the scaled canvas that is in the image.
    pub area: PixelArea,
}

impl Preview {
    /// Color at a position on the canvas, if it lies in this part.
    pub fn color_at(&self, point: Point) -> Option<Rgba8> {
        let position = |value: f32, scaled: u32, side: u32, start: i32| {
            let position = (value / side as f32 * scaled as f32).floor() as i64 - i64::from(start);
            u32::try_from(position).ok()
        };
        let (scaled, canvas) = (self.scaled_canvas, self.canvas);
        let x = position(point.x, scaled.width, canvas.width, self.area.left)?;
        let y = position(point.y, scaled.height, canvas.height, self.area.top)?;
        self.pixels.get(x, y)
    }
}

#[derive(Debug)]
pub enum WorkerEvent {
    /// What is visible, with the size of every layer's content.
    Preview(Box<Preview>, HashMap<LayerId, Size>),
    /// The whole canvas in less detail, which is there before other parts are composed.
    Overview(Box<Preview>, Box<Histogram>),
    Thumbnails(Vec<(LayerId, PixelBuffer)>),
    /// Outlines on the canvas that the magic wand found.
    Selected(Vec<Vec<Point>>, Combine),
    /// The darkest and brightest colors of a layer.
    TonalRange(LayerId, (f32, f32)),
    /// What may be behind a layer.
    Backdrop(LayerId, PixelBuffer),
    /// How removing a background is going.
    Removal {
        cancelled: Arc<AtomicBool>,
        event: RemovalEvent,
    },
    Fonts(Vec<String>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct PreviewRequest {
    pub document: Document,
    pub scale: f32,
    /// The part to compose, in pixels of the scaled canvas.
    pub area: PixelArea,
    /// The layer to show hidden parts of.
    pub revealed: Option<LayerId>,
}

/// A click with the magic wand.
#[derive(Clone, Debug)]
pub struct WandRequest {
    pub document: Document,
    pub start: Point,
    pub tolerance: f32,
    pub everywhere: bool,
    pub combine: Combine,
}

enum Request {
    Preview(PreviewRequest),
    Wand(WandRequest),
    TonalRange(Box<Layer>),
    Backdrop(Box<Layer>),
}

/// Composes previews on its own thread, always for the newest version of the document.
#[derive(Debug)]
pub struct PreviewWorker {
    requests: Sender<Request>,
}

impl PreviewWorker {
    pub fn start(
        renderer: Arc<Renderer>,
        report: impl Fn(WorkerEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, receiver) = crossbeam_channel::unbounded();
        thread::Builder::new()
            .name("compose".into())
            .spawn(move || {
                Worker {
                    renderer,
                    report,
                    receiver,
                    composer: Composer::new(),
                    overview_of: None,
                    thumbnails_of: HashMap::new(),
                    fonts_reported: false,
                }
                .run();
            })?;
        Ok(Self { requests })
    }

    pub fn select(&self, request: WandRequest) {
        let _ = self.requests.send(Request::Wand(request));
    }

    pub fn preview(&self, request: PreviewRequest) {
        let _ = self.requests.send(Request::Preview(request));
    }

    pub fn measure_tones(&self, layer: Layer) {
        let _ = self.requests.send(Request::TonalRange(Box::new(layer)));
    }

    pub fn guess_backdrop(&self, layer: Layer) {
        let _ = self.requests.send(Request::Backdrop(Box::new(layer)));
    }
}

/// The part of the scaled canvas to compose so that `visible` can be shown, with some room for
/// moving the view.
pub fn area_to_compose(canvas: Size, visible: PixelArea) -> PixelArea {
    let whole = PixelArea::whole(canvas);
    if canvas.width as f32 * canvas.height as f32 <= WHOLE_CANVAS_PIXELS {
        return whole;
    }
    let size = visible.size();
    let room = size.width.max(size.height) as f32 / 8.0;
    visible.expanded(room).intersection(whole)
}

struct Worker<F> {
    renderer: Arc<Renderer>,
    report: F,
    receiver: Receiver<Request>,
    composer: Composer,
    overview_of: Option<Document>,
    thumbnails_of: HashMap<LayerId, Layer>,
    fonts_reported: bool,
}

impl<F: Fn(WorkerEvent)> Worker<F> {
    fn run(&mut self) {
        while let Ok(request) = self.receiver.recv() {
            // Only the newest preview matters.
            let mut preview = None;
            let waiting: Vec<Request> = self.receiver.try_iter().collect();
            for request in iter::once(request).chain(waiting) {
                match request {
                    Request::Preview(request) => preview = Some(request),
                    Request::Wand(request) => self.select(&request),
                    Request::TonalRange(layer) => self.measure_tones(*layer),
                    Request::Backdrop(layer) => self.guess_backdrop(&layer),
                }
            }
            if let Some(request) = preview
                && let Err(error) = self.compose(&request)
            {
                (self.report)(WorkerEvent::Failed(error.to_string()));
            }
        }
    }

    fn compose(&mut self, request: &PreviewRequest) -> Result<(), BufferError> {
        let document = &request.document;
        self.composer.revealed = request.revealed;
        let preview = self.part(document, request.scale, request.area);
        self.composer.revealed = None;
        let preview = preview?;
        let sizes = document
            .layers()
            .iter()
            .map(|layer| Ok((layer.id(), self.composer.content_size(layer)?)))
            .collect::<Result<_, _>>()?;
        (self.report)(WorkerEvent::Preview(Box::new(preview), sizes));

        // Everything else can wait while the user is changing something.
        if self.receiver.is_empty() && self.overview_of.as_ref() != Some(document) {
            let canvas = document.canvas();
            let pixels = canvas.width as f32 * canvas.height as f32;
            let scale = PREVIEW_SCALES
                .into_iter()
                .rev()
                .find(|scale| pixels * scale * scale <= OVERVIEW_PIXELS)
                .unwrap_or(PREVIEW_SCALES[0]);
            let whole = PixelArea::whole(scaled_canvas(document, scale));
            let overview = self.part(document, scale, whole)?;
            let histogram = histogram(&overview.pixels);
            (self.report)(WorkerEvent::Overview(
                Box::new(overview),
                Box::new(histogram),
            ));
            self.overview_of = Some(document.clone());
        }
        if self.receiver.is_empty() {
            self.update_thumbnails(document)?;
        }
        if self.receiver.is_empty() && !self.fonts_reported {
            // Listing the fonts takes a while the first time.
            self.fonts_reported = true;
            (self.report)(WorkerEvent::Fonts(self.composer.font_names()));
        }
        Ok(())
    }

    fn part(
        &mut self,
        document: &Document,
        scale: f32,
        area: PixelArea,
    ) -> Result<Preview, BufferError> {
        let pixels = self.composer.preview(document, scale, area)?;
        Ok(Preview {
            image: self.renderer.upload(&pixels),
            pixels,
            canvas: document.canvas(),
            scaled_canvas: scaled_canvas(document, scale),
            area,
        })
    }

    fn update_thumbnails(&mut self, document: &Document) -> Result<(), BufferError> {
        self.thumbnails_of
            .retain(|id, _| document.layer(*id).is_some());
        let mut thumbnails = Vec::new();
        for layer in document.layers() {
            let mut appearance = layer.clone();
            // Moving a layer changes nothing about its picture.
            appearance.transform = Transform::at(Point::default());
            appearance.name.clear();
            appearance.opacity = 1.0;
            appearance.visible = true;
            if self.thumbnails_of.get(&layer.id()) != Some(&appearance) {
                let thumbnail = self.composer.thumbnail(layer, THUMBNAIL_SIDE)?;
                thumbnails.push((layer.id(), thumbnail));
                self.thumbnails_of.insert(layer.id(), appearance);
            }
        }
        if !thumbnails.is_empty() {
            (self.report)(WorkerEvent::Thumbnails(thumbnails));
        }
        Ok(())
    }

    fn select(&mut self, request: &WandRequest) {
        (self.report)(match self.composer.render(&request.document, 1.0) {
            Ok(image) => {
                let start = (request.start.x as u32, request.start.y as u32);
                let outlines =
                    compose::similar_area(&image, start, request.tolerance, request.everywhere);
                WorkerEvent::Selected(outlines, request.combine)
            }
            Err(error) => WorkerEvent::Failed(error.to_string()),
        });
    }

    fn guess_backdrop(&mut self, layer: &Layer) {
        (self.report)(match self.composer.backdrop(&appearance(layer)) {
            Ok(image) => WorkerEvent::Backdrop(layer.id(), image),
            Err(error) => WorkerEvent::Failed(error.to_string()),
        });
    }

    fn measure_tones(&mut self, mut layer: Layer) {
        let id = layer.id();
        layer.levels = document::Levels::default();
        layer.curves = document::Curves::default();
        (self.report)(match self.composer.thumbnail(&layer, 512) {
            Ok(image) => WorkerEvent::TonalRange(id, tonal_range(&image)),
            Err(error) => WorkerEvent::Failed(error.to_string()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_canvases_are_composed_around_what_is_visible() {
        let small = Size::new(1000, 800);
        let visible = PixelArea {
            left: 100,
            top: 100,
            right: 300,
            bottom: 200,
        };
        assert_eq!(area_to_compose(small, visible), PixelArea::whole(small));
        let area = area_to_compose(Size::new(6000, 4000), visible);
        assert!(area.contains(visible));
        assert!(area.right < 400 && area.left > 50);
    }
}
