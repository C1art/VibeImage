use std::{collections::HashMap, fmt, sync::Arc};

use document::{
    Adjustments, Curves, Document, Filters, Layer, LayerContent, LayerId, Levels, Mask, Retouch,
};
use pixels::{BufferError, PixelBuffer, Rgba8, Size};
use rayon::prelude::*;

use crate::{
    adjust,
    blend::{Premultiplied, blend, unpremultiply},
    blur,
    raster::{Raster, Sampler},
    retouch, shape,
    text::TextRenderer,
};

/// Renders documents, reusing work from earlier renders where a layer didn't change.
#[derive(Default)]
pub struct Composer {
    text: Option<TextRenderer>,
    layers: HashMap<LayerId, CachedLayer>,
}

impl fmt::Debug for Composer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Composer")
            .field("cached_layers", &self.layers.len())
            .finish_non_exhaustive()
    }
}

struct CachedLayer {
    content: LayerContent,
    /// The content with `retouches` applied, before adjustments.
    retouched: Arc<PixelBuffer>,
    retouches: Vec<Retouch>,
    /// The state before the newest retouch, which keeps changing while it is being painted.
    before_newest: Option<Arc<PixelBuffer>>,
    finished: Option<Finished>,
}

struct Finished {
    adjustments: Adjustments,
    levels: Levels,
    curves: Curves,
    filters: Filters,
    mask: Option<Mask>,
    raster: Raster,
}

/// A layer as it appears on one particular render target.
struct Placed<'a> {
    layer: &'a Layer,
    sampler: Sampler<'a>,
    /// From target pixels to content pixels.
    to_content: document::Affine,
    /// Target rows and columns that the layer can touch.
    columns: std::ops::Range<usize>,
    rows: std::ops::Range<usize>,
}

impl Composer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Names of the installed fonts. Slow the first time.
    pub fn font_names(&mut self) -> Vec<String> {
        self.text.get_or_insert_with(TextRenderer::new).font_names()
    }

    /// Size of a layer's content before its transform.
    pub fn content_size(&mut self, layer: &Layer) -> Result<Size, BufferError> {
        match layer.content.size() {
            Some(size) => Ok(size),
            None => self
                .update_layer(layer)
                .map(|cached| cached.retouched.size()),
        }
    }

    /// Renders the whole canvas, scaled by `scale`.
    pub fn render(&mut self, document: &Document, scale: f32) -> Result<PixelBuffer, BufferError> {
        let canvas = document.canvas();
        let scaled = |side: u32| ((side as f32 * scale).round() as u32).max(1);
        let size = Size::new(scaled(canvas.width), scaled(canvas.height));
        self.layers
            .retain(|id, _| document.layers().iter().any(|layer| layer.id() == *id));

        let visible: Vec<&Layer> = document
            .layers()
            .iter()
            .filter(|layer| layer.visible && layer.opacity > 0.0)
            .collect();
        for layer in &visible {
            let content = self.update_layer(layer)?.retouched.size();
            let layer_scale = layer.transform.to_canvas(content).mean_scale() * scale;
            self.finish_layer(layer, layer_scale)?;
        }
        let placed: Vec<Placed<'_>> = visible
            .iter()
            .filter_map(|layer| {
                let finished = self.layers.get(&layer.id())?.finished.as_ref()?;
                place(layer, finished, size, scale)
            })
            .collect();

        let mut output = PixelBuffer::filled(size, Rgba8::default())?;
        let width = size.width as usize;
        output
            .pixels_mut()
            .par_chunks_mut(width)
            .enumerate()
            .for_each_init(
                || vec![[0.0; 4]; width],
                |row: &mut Vec<Premultiplied>, (y, target)| {
                    row.fill([0.0; 4]);
                    for layer in placed.iter().filter(|layer| layer.rows.contains(&y)) {
                        layer.blend_row(y, row);
                    }
                    for (target, color) in target.iter_mut().zip(row) {
                        *target = unpremultiply(*color);
                    }
                },
            );
        Ok(output)
    }

    /// Brings the content with its retouches up to date.
    fn update_layer(&mut self, layer: &Layer) -> Result<&mut CachedLayer, BufferError> {
        let mut reusable = self
            .layers
            .remove(&layer.id())
            .filter(|cached| cached.content == layer.content);
        if let Some(cached) = &mut reusable
            && !layer.retouches.starts_with(&cached.retouches)
        {
            // Drop the newest retouch: it was undone, or is a stroke that has grown since.
            cached.retouches.pop();
            cached.finished = None;
            match cached.before_newest.take() {
                Some(before) if layer.retouches.starts_with(&cached.retouches) => {
                    cached.retouched = before;
                }
                _ => reusable = None,
            }
        }
        let mut cached = match reusable {
            Some(cached) => cached,
            None => CachedLayer {
                retouched: self.draw_content(&layer.content)?,
                content: layer.content.clone(),
                retouches: Vec::new(),
                before_newest: None,
                finished: None,
            },
        };
        if let Some((newest, older)) = layer.retouches[cached.retouches.len()..].split_last() {
            // Otherwise this would keep the old pixels alive and force a copy of them.
            cached.before_newest = None;
            if !older.is_empty() {
                let pixels = Arc::make_mut(&mut cached.retouched);
                for retouch in older {
                    retouch::apply(pixels, retouch);
                }
            }
            cached.before_newest = Some(Arc::clone(&cached.retouched));
            retouch::apply(Arc::make_mut(&mut cached.retouched), newest);
            cached.retouches.clone_from(&layer.retouches);
            cached.finished = None;
        }
        Ok(self
            .layers
            .entry(layer.id())
            .insert_entry(cached)
            .into_mut())
    }

    /// Applies adjustments, filters and the mask, and prepares for sampling at `scale`.
    fn finish_layer(&mut self, layer: &Layer, scale: f32) -> Result<(), BufferError> {
        let Some(cached) = self.layers.get_mut(&layer.id()) else {
            return Ok(());
        };
        let is_current = cached.finished.as_ref().is_some_and(|finished| {
            finished.adjustments == layer.adjustments
                && finished.levels == layer.levels
                && finished.curves == layer.curves
                && finished.filters == layer.filters
                && finished.mask == layer.mask
        });
        if !is_current {
            let mut pixels = PixelBuffer::clone(&cached.retouched);
            adjust::apply(&mut pixels, &layer.adjustments);
            adjust::apply_tones(&mut pixels, &layer.levels, &layer.curves);
            if layer.filters.grayscale {
                adjust::grayscale(&mut pixels);
            }
            if layer.filters.invert {
                adjust::invert(&mut pixels);
            }
            let margin = blur_margin(layer);
            if margin > 0 {
                pixels = padded(&pixels, margin);
            }
            blur::blur(&mut pixels, blur_deviation(layer))?;
            blur::sharpen(&mut pixels, layer.filters.sharpen)?;
            if let Some(mask) = &layer.mask {
                retouch::apply_mask(&mut pixels, mask, margin);
            }
            cached.finished = Some(Finished {
                adjustments: layer.adjustments,
                levels: layer.levels,
                curves: layer.curves.clone(),
                filters: layer.filters,
                mask: layer.mask.clone(),
                raster: Raster::new(pixels),
            });
        }
        if let Some(finished) = &mut cached.finished {
            finished.raster.prepare(scale);
        }
        Ok(())
    }

    fn draw_content(&mut self, content: &LayerContent) -> Result<Arc<PixelBuffer>, BufferError> {
        Ok(match content {
            LayerContent::Image(pixels) => Arc::clone(pixels),
            LayerContent::Paint(size) => Arc::new(PixelBuffer::filled(*size, Rgba8::default())?),
            LayerContent::Shape(shape) => Arc::new(shape::draw(shape)?),
            LayerContent::Text(text) => {
                let renderer = self.text.get_or_insert_with(TextRenderer::new);
                Arc::new(renderer.draw(text)?)
            }
        })
    }
}

/// Far beyond what the editor offers. Damaged projects can contain anything.
const MAX_BLUR: f32 = 200.0;

fn blur_deviation(layer: &Layer) -> f32 {
    layer.filters.blur.min(MAX_BLUR)
}

/// Images keep their hard edges, but anything drawn needs room for its blur to spread.
fn blur_margin(layer: &Layer) -> u32 {
    match layer.content {
        LayerContent::Image(_) => 0,
        _ => (blur_deviation(layer) * 3.0).ceil() as u32,
    }
}

fn padded(image: &PixelBuffer, margin: u32) -> PixelBuffer {
    let size = image.size();
    let target = Size::new(size.width + margin * 2, size.height + margin * 2);
    let Ok(mut result) = PixelBuffer::filled(target, Rgba8::default()) else {
        return image.clone();
    };
    let (margin, width) = (margin as usize, size.width as usize);
    let rows = result
        .pixels_mut()
        .chunks_mut(target.width as usize)
        .skip(margin);
    for (target, source) in rows.zip(image.pixels().chunks(width)) {
        target[margin..margin + width].copy_from_slice(source);
    }
    result
}

fn place<'a>(
    layer: &'a Layer,
    finished: &'a Finished,
    target: Size,
    scale: f32,
) -> Option<Placed<'a>> {
    let raster = &finished.raster;
    // The margin is the same on all sides, so the center stays where it is.
    let content = raster.size();
    let mut to_target = layer.transform.to_canvas(content);
    for value in [
        &mut to_target.a,
        &mut to_target.b,
        &mut to_target.c,
        &mut to_target.d,
        &mut to_target.x,
        &mut to_target.y,
    ] {
        *value *= scale;
    }
    let corners = to_target.corners(content);
    // One extra pixel for soft edges.
    let range = |values: [f32; 4], length: u32| {
        let start = values.iter().copied().fold(f32::INFINITY, f32::min) - 1.0;
        let end = values.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 1.0;
        start.clamp(0.0, length as f32) as usize..end.clamp(0.0, length as f32) as usize
    };
    Some(Placed {
        layer,
        sampler: raster.sampler(to_target.mean_scale()),
        to_content: to_target.inverse()?,
        columns: range(corners.map(|corner| corner.x), target.width),
        rows: range(corners.map(|corner| corner.y), target.height),
    })
}

impl Placed<'_> {
    fn blend_row(&self, y: usize, row: &mut [Premultiplied]) {
        let inverse = self.to_content;
        let y = y as f32 + 0.5;
        for x in self.columns.clone() {
            let position = inverse.apply(document::Point::new(x as f32 + 0.5, y));
            let color = self.sampler.sample(position.x, position.y);
            if color[3] > 0.0 {
                let color = color.map(|channel| channel * self.layer.opacity);
                row[x] = blend(self.layer.blend, row[x], color);
            }
        }
    }
}
