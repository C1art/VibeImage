use std::{collections::HashMap, io, thread};

use compose::Composer;
use crossbeam_channel::Sender;
use document::{Document, LayerId};
use pixels::{BufferError, PixelBuffer, Size};
use render::GpuImage;

/// The canvas as it looked when the preview was requested.
#[derive(Debug)]
pub struct Preview {
    pub image: GpuImage,
    /// The same pixels, for picking colors.
    pub pixels: PixelBuffer,
    pub content_sizes: HashMap<LayerId, Size>,
}

#[derive(Debug)]
pub enum WorkerEvent {
    Preview(Preview),
    Fonts(Vec<String>),
    Failed(String),
}

struct Request {
    document: Document,
    scale: f32,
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
                    let request = receiver.try_iter().last().unwrap_or(request);
                    report(match compose(&mut composer, &request) {
                        Ok((image, content_sizes)) => WorkerEvent::Preview(Preview {
                            image: renderer.upload(&image),
                            pixels: image,
                            content_sizes,
                        }),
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

    pub fn request(&self, document: Document, scale: f32) {
        let _ = self.requests.send(Request { document, scale });
    }
}

fn compose(
    composer: &mut Composer,
    request: &Request,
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
