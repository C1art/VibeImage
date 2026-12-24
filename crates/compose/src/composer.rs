use std::{collections::HashMap, fmt};

use document::{Affine, BlendMode, Document, Effects, Layer, LayerId, Point, Transform};
use pixels::{BufferError, PixelBuffer, Rgba8, Size};
use rayon::prelude::*;

use crate::{
    PixelArea,
    blend::{Premultiplied, blend, premultiply, unpremultiply},
    layer::{CachedLayer, Finished},
    raster::{Raster, Sampler},
    text::TextRenderer,
};

/// Renders documents, reusing work from earlier renders where a layer didn't change.
#[derive(Default)]
pub struct Composer {
    text: Option<TextRenderer>,
    layers: HashMap<LayerId, CachedLayer>,
    /// Shows faintly what the mask of this layer hides, for painting on that mask.
    pub revealed: Option<LayerId>,
}

impl fmt::Debug for Composer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Composer")
            .field("cached_layers", &self.layers.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quality {
    /// Works on the full content.
    Exact,
    /// Works on smaller versions of the content and only on the parts that show.
    Preview,
}

/// How one layer gets onto the render target.
#[derive(Clone, Copy)]
struct Placing {
    /// How often the content is halved before anything is done with it.
    level: usize,
    /// From content pixels at that level to target pixels.
    to_target: Affine,
    /// How far the shadow is from the layer, in target pixels.
    shadow_offset: Point,
}

/// Pixels as they appear on one particular render target.
struct Placed<'a> {
    opacity: f32,
    blend: BlendMode,
    sampler: Sampler<'a>,
    /// From target pixels to content pixels.
    to_content: Affine,
    /// Target rows and columns that the pixels can touch.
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
            None => cached(&mut self.layers, layer).size(0, &mut self.text),
        }
    }

    /// Renders the whole canvas, scaled by `scale`.
    pub fn render(&mut self, document: &Document, scale: f32) -> Result<PixelBuffer, BufferError> {
        let whole = PixelArea::whole(scaled_canvas(document, scale));
        self.draw(document, scale, whole, Quality::Exact)
    }

    /// Quickly renders a part of the canvas for showing it on screen.
    ///
    /// `area` is in pixels of the scaled canvas. At scales below 1, details can differ slightly
    /// from the real result.
    pub fn preview(
        &mut self,
        document: &Document,
        scale: f32,
        area: PixelArea,
    ) -> Result<PixelBuffer, BufferError> {
        self.draw(document, scale, area, Quality::Preview)
    }

    fn draw(
        &mut self,
        document: &Document,
        scale: f32,
        area: PixelArea,
        quality: Quality,
    ) -> Result<PixelBuffer, BufferError> {
        self.layers
            .retain(|id, _| document.layers().iter().any(|layer| layer.id() == *id));
        self.draw_layers(document.layers(), scale, area, quality)
    }

    /// A small picture of one layer by itself, at most `side` pixels wide and high.
    pub fn thumbnail(&mut self, layer: &Layer, side: u32) -> Result<PixelBuffer, BufferError> {
        let content = self.content_size(layer)?;
        let scale = (side as f32 / content.width.max(content.height) as f32).min(1.0);
        let scaled = |side: u32| ((side as f32 * scale).round() as u32).max(1);
        let size = Size::new(scaled(content.width), scaled(content.height));
        let mut alone = layer.clone();
        alone.visible = true;
        alone.opacity = 1.0;
        alone.blend = BlendMode::Normal;
        alone.effects = Effects::default();
        alone.transform = Transform::at(Point::new(
            size.width as f32 / scale / 2.0,
            size.height as f32 / scale / 2.0,
        ));
        self.draw_layers(&[alone], scale, PixelArea::whole(size), Quality::Preview)
    }

    fn draw_layers(
        &mut self,
        layers: &[Layer],
        scale: f32,
        area: PixelArea,
        quality: Quality,
    ) -> Result<PixelBuffer, BufferError> {
        let size = area.size();
        let mut placings = Vec::new();
        for layer in layers {
            if !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            let is_revealed = self.revealed == Some(layer.id());
            let entry = cached(&mut self.layers, layer);
            let placing = placing(layer, entry, scale, area, quality, &mut self.text)?;
            let needed = match quality {
                Quality::Exact => None,
                Quality::Preview => {
                    let Some(needed) = placing.needed(size) else {
                        continue;
                    };
                    Some(needed)
                }
            };
            if let Some(finished) =
                entry.finish(layer, is_revealed, placing.level, needed, &mut self.text)?
            {
                let scale = placing.to_target.mean_scale();
                finished.raster.prepare(scale);
                if let Some(shadow) = &mut finished.shadow {
                    shadow.prepare(scale);
                }
                placings.push((layer, placing));
            }
        }
        let placed: Vec<Placed<'_>> = placings
            .iter()
            .filter_map(|(layer, placing)| {
                let finished = self.layers.get(&layer.id())?.finished(placing.level)?;
                Some(place(layer, finished, placing, size))
            })
            .flatten()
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
}

/// The canvas size after scaling it, in whole pixels.
pub fn scaled_canvas(document: &Document, scale: f32) -> Size {
    let scaled = |side: u32| ((side as f32 * scale).round() as u32).max(1);
    let canvas = document.canvas();
    Size::new(scaled(canvas.width), scaled(canvas.height))
}

fn cached<'a>(layers: &'a mut HashMap<LayerId, CachedLayer>, layer: &Layer) -> &'a mut CachedLayer {
    let entry = layers
        .entry(layer.id())
        .or_insert_with(|| CachedLayer::new(&layer.content));
    if !entry.is_for(&layer.content) {
        *entry = CachedLayer::new(&layer.content);
    }
    entry
}

fn placing(
    layer: &Layer,
    cached: &mut CachedLayer,
    scale: f32,
    area: PixelArea,
    quality: Quality,
    text: &mut Option<TextRenderer>,
) -> Result<Placing, BufferError> {
    let full = cached.size(0, text)?;
    let canvas = layer.transform.to_canvas(full);
    let content_scale = canvas.mean_scale();
    let level = match quality {
        Quality::Exact => 0,
        Quality::Preview => {
            let smallest = full.width.min(full.height).max(1).ilog2() as usize;
            Raster::level_for(content_scale * scale).min(smallest)
        }
    };
    let size = cached.size(level, text)?;
    let (x, y) = (
        full.width as f32 / size.width as f32 * scale,
        full.height as f32 / size.height as f32 * scale,
    );
    let shadow = layer.effects.shadow.map_or(Point::default(), |s| s.offset);
    Ok(Placing {
        level,
        to_target: Affine {
            a: canvas.a * x,
            b: canvas.b * x,
            c: canvas.c * y,
            d: canvas.d * y,
            x: canvas.x * scale - area.left as f32,
            y: canvas.y * scale - area.top as f32,
        },
        shadow_offset: Point::new(
            shadow.x * content_scale * scale,
            shadow.y * content_scale * scale,
        ),
    })
}

impl Placing {
    /// The content that shows on the target. `None` if it is squashed to nothing.
    fn needed(&self, target: Size) -> Option<PixelArea> {
        let inverse = self.to_target.inverse()?;
        let around = |offset: Point| {
            let (width, height) = (target.width as f32, target.height as f32);
            let corners = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
            PixelArea::around(
                corners.map(|(x, y)| inverse.apply(Point::new(x - offset.x, y - offset.y))),
            )
        };
        // Colors are interpolated between neighboring pixels.
        let shadow = around(self.shadow_offset);
        Some(around(Point::default()).union(shadow).expanded(2.0))
    }
}

/// The shadow, if any, and the layer itself.
fn place<'a>(
    layer: &Layer,
    finished: &'a Finished,
    placing: &Placing,
    target: Size,
) -> impl Iterator<Item = Placed<'a>> {
    let to_target = placing.to_target;
    let start = to_target.apply(Point::new(
        finished.area.left as f32,
        finished.area.top as f32,
    ));
    let (opacity, blend) = (layer.opacity, layer.blend);
    let place = move |raster: &'a Raster, offset: Point, blend: BlendMode| {
        let to_target = Affine {
            x: start.x + offset.x,
            y: start.y + offset.y,
            ..to_target
        };
        let corners = to_target.corners(raster.size());
        // One extra pixel for soft edges.
        let range = |values: [f32; 4], length: u32| {
            let start = values.iter().copied().fold(f32::INFINITY, f32::min) - 1.0;
            let end = values.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 1.0;
            start.clamp(0.0, length as f32) as usize..end.clamp(0.0, length as f32) as usize
        };
        Some(Placed {
            opacity,
            blend,
            sampler: raster.sampler(to_target.mean_scale()),
            to_content: to_target.inverse()?,
            columns: range(corners.map(|corner| corner.x), target.width),
            rows: range(corners.map(|corner| corner.y), target.height),
        })
    };
    let shadow = finished
        .shadow
        .as_ref()
        .and_then(|shadow| place(shadow, placing.shadow_offset, BlendMode::Normal));
    let layer = place(&finished.raster, Point::default(), blend);
    shadow.into_iter().chain(layer)
}

impl Placed<'_> {
    fn blend_row(&self, y: usize, row: &mut [Premultiplied]) {
        let inverse = self.to_content;
        if let Some((left, top)) = inverse.whole_offset()
            && let Some(source) = self.sampler.unscaled_row(y as i64 + top)
        {
            self.blend_unscaled(source, left, row);
            return;
        }
        let y = y as f32 + 0.5;
        for x in self.columns.clone() {
            let position = inverse.apply(Point::new(x as f32 + 0.5, y));
            let color = self.sampler.sample(position.x, position.y);
            if color[3] > 0.0 {
                let color = color.map(|channel| channel * self.opacity);
                row[x] = blend(self.blend, row[x], color);
            }
        }
    }

    /// Images are mostly looked at and saved without being scaled or turned, so this is worth it.
    fn blend_unscaled(&self, source: &[[u8; 4]], left: i64, row: &mut [Premultiplied]) {
        // The columns of the target that have a pixel in the source.
        let clamped = |x: i64| x.clamp(0, row.len() as i64) as usize;
        let (start, end) = (clamped(-left), clamped(source.len() as i64 - left));
        if start >= end {
            return;
        }
        let source = &source[(start as i64 + left) as usize..];
        let is_plain = self.blend == BlendMode::Normal && self.opacity >= 1.0;
        for (target, pixel) in row[start..end].iter_mut().zip(source) {
            if is_plain && pixel[3] == u8::MAX {
                *target = premultiply(*pixel);
            } else if pixel[3] > 0 {
                let color = premultiply(*pixel).map(|channel| channel * self.opacity);
                *target = blend(self.blend, *target, color);
            }
        }
    }
}
