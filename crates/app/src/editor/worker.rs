use std::{collections::HashMap, io, iter, thread};

use compose::Composer;
use crossbeam_channel::Sender;
use document::{Document, LayerId, Point};
use pixels::{BufferError, PixelBuffer, Size};
use render::GpuImage;

use super::tones::{Histogram, histogram};

/// The canvas as it looked when the preview was requested.
#[derive(Debug)]
pub struct Preview {
    pub image: GpuImage,
    /// The same pixels, for picking colors.
    pub pixels: PixelBuffer,
    pub content_sizes: HashMap<LayerId, Size>,
    pub histogram: Histogram,
}

#[derive(Debug)]
pub enum WorkerEvent {
    Preview(Box<Preview>),
    /// Outlines on the canvas that the magic wand found.
    Selected(Vec<Vec<Point>>),
    Fonts(Vec<String>),
    Failed(String),
}

struct PreviewRequest {
    document: Document,
    scale: f32,
}

/// A click with the magic wand.
#[derive(Clone, Debug)]
pub struct WandRequest {
    pub document: Document,
    pub start: Point,
    pub tolerance: f32,
    pub everywhere: bool,
}

enum Request {
    Preview(PreviewRequest),
    Wand(WandRequest),
}

/// Composes previews on its own thread, always for the newest version of the document.
#[derive(Debug)]
pub struct PreviewWorker {
    requests: Sender<Request>,
}

impl PreviewWorker {
    pub fn start(
        renderer: std::sync::Arc<render::Renderer>,
        report: impl Fn(WorkerEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, receiver) = crossbeam_channel::unbounded::<Request>();
        thread::Builder::new()
            .name("compose".into())
            .spawn(move || {
                let mut composer = Composer::new();
                let mut fonts_reported = false;
                while let Ok(request) = receiver.recv() {
                    // Only the newest preview matters.
                    let mut preview = None;
                    for request in iter::once(request).chain(receiver.try_iter()) {
                        match request {
                            Request::Preview(request) => preview = Some(request),
                            Request::Wand(request) => report(select(&mut composer, &request)),
                        }
                    }
                    let Some(request) = preview else { continue };
                    report(match compose(&mut composer, &request) {
                        Ok((image, content_sizes)) => WorkerEvent::Preview(Box::new(Preview {
                            image: renderer.upload(&image),
                            histogram: histogram(&image),
                            pixels: image,
                            content_sizes,
                        })),
                        Err(error) => WorkerEvent::Failed(error.to_string()),
                    });
                    if !fonts_reported {
                        // Afterwards, because listing the fonts takes a while.
                        fonts_reported = true;
                        report(WorkerEvent::Fonts(composer.font_names()));
                    }
                }
            })?;
        Ok(Self { requests })
    }

    pub fn select(&self, request: WandRequest) {
        let _ = self.requests.send(Request::Wand(request));
    }

    pub fn request(&self, document: Document, scale: f32) {
        let _ = self
            .requests
            .send(Request::Preview(PreviewRequest { document, scale }));
    }
}

fn select(composer: &mut Composer, request: &WandRequest) -> WorkerEvent {
    match composer.render(&request.document, 1.0) {
        Ok(image) => {
            let start = (request.start.x as u32, request.start.y as u32);
            WorkerEvent::Selected(compose::similar_area(
                &image,
                start,
                request.tolerance,
                request.everywhere,
            ))
        }
        Err(error) => WorkerEvent::Failed(error.to_string()),
    }
}

fn compose(
    composer: &mut Composer,
    request: &PreviewRequest,
) -> Result<(PixelBuffer, HashMap<LayerId, Size>), BufferError> {
    let image = composer.render(&request.document, request.scale)?;
    let sizes = request
        .document
        .layers()
        .iter()
        .map(|layer| Ok((layer.id(), composer.content_size(layer)?)))
        .collect::<Result<_, _>>()?;
    Ok((image, sizes))
}
