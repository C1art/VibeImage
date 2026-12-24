//! What has already been computed for a layer, so that small changes stay quick.

use std::{collections::HashMap, sync::Arc};

use document::{
    Adjustments, CopySource, Curves, Effects, Filters, Layer, LayerContent, Levels, Mask, Point,
    Retouch, ShapeContent,
};
use pixels::{BufferError, PixelBuffer, Rgba8, Size};

use crate::{
    PixelArea, adjust, blur,
    cut::Cut,
    effects,
    raster::{Raster, halved},
    retouch, shape,
    text::TextRenderer,
};

/// Smaller layers are always finished as a whole.
const SMALL: u64 = 3_000_000;
/// How many sizes of a layer are kept. The preview, its overview and the thumbnail each use one.
const MAX_LEVELS: usize = 4;
/// Finished around what is needed, so that moving a bit needs nothing new.
const SLACK: f32 = 256.0;
/// How visible hidden parts are where a mask is being painted.
const HINT: f32 = 0.35;

/// Content that has been worked on at one or more sizes. Level 0 is the full size, and each
/// further one has half the size of the one before.
pub(crate) struct CachedLayer {
    content: LayerContent,
    originals: HashMap<usize, Arc<PixelBuffer>>,
    edited: HashMap<usize, Edited>,
}

/// The content with its retouches.
struct Edited {
    retouches: Vec<Retouch>,
    pixels: Arc<PixelBuffer>,
    /// What the newest retouch has replaced. It keeps changing while it is being painted.
    before_newest: Option<(PixelArea, PixelBuffer)>,
    cut: Option<Cut>,
    finished: Option<Finished>,
}

/// With adjustments, filters, mask and effects.
pub(crate) struct Finished {
    adjustments: Adjustments,
    levels: Levels,
    curves: Curves,
    filters: Filters,
    effects: Effects,
    mask: Option<Mask>,
    /// Whether what the mask hides is faintly visible.
    is_revealed: bool,
    /// The part that is correct.
    usable: PixelArea,
    /// The part that the rasters have.
    pub area: PixelArea,
    pub raster: Raster,
    pub shadow: Option<Raster>,
}

impl Finished {
    fn is_current(&self, layer: &Layer, is_revealed: bool, needed: PixelArea) -> bool {
        self.adjustments == layer.adjustments
            && self.levels == layer.levels
            && self.curves == layer.curves
            && self.filters == layer.filters
            && self.effects == layer.effects
            && self.mask == layer.mask
            && self.is_revealed == is_revealed
            && self.usable.contains(needed)
    }
}

impl CachedLayer {
    pub fn new(content: &LayerContent) -> Self {
        Self {
            content: content.clone(),
            originals: HashMap::new(),
            edited: HashMap::new(),
        }
    }

    pub fn is_for(&self, content: &LayerContent) -> bool {
        self.content == *content
    }

    /// Size at a level. Text has to be drawn to know it.
    pub fn size(
        &mut self,
        level: usize,
        text: &mut Option<TextRenderer>,
    ) -> Result<Size, BufferError> {
        let full = match self.content.size() {
            Some(size) => size,
            None => self.original(0, text)?.size(),
        };
        Ok((0..level).fold(full, |size, _| {
            Size::new(size.width.div_ceil(2), size.height.div_ceil(2))
        }))
    }

    fn original(
        &mut self,
        level: usize,
        text: &mut Option<TextRenderer>,
    ) -> Result<Arc<PixelBuffer>, BufferError> {
        if let Some(original) = self.originals.get(&level) {
            return Ok(Arc::clone(original));
        }
        let content = self.content.clone();
        let original = match &content {
            LayerContent::Image(pixels) if level == 0 => Arc::clone(pixels),
            LayerContent::Text(content) if level == 0 => {
                let renderer = text.get_or_insert_with(TextRenderer::new);
                Arc::new(renderer.draw(content)?)
            }
            LayerContent::Image(_) | LayerContent::Text(_) => {
                Arc::new(halved(&*self.original(level - 1, text)?))
            }
            LayerContent::Paint(_) => Arc::new(PixelBuffer::filled(
                self.size(level, text)?,
                Rgba8::default(),
            )?),
            LayerContent::Shape(shape) => {
                let size = self.size(level, text)?;
                let scale = size.width as f32 / shape.size.width as f32;
                Arc::new(shape::draw(&ShapeContent {
                    size,
                    stroke_width: shape.stroke_width.map(|width| width * scale),
                    corner_radius: shape.corner_radius * scale,
                    ..*shape
                })?)
            }
        };
        self.originals.insert(level, Arc::clone(&original));
        Ok(original)
    }

    pub fn finished(&self, level: usize) -> Option<&Finished> {
        self.edited.get(&level)?.finished.as_ref()
    }

    /// Brings the retouches at a level up to date.
    fn edit(
        &mut self,
        layer: &Layer,
        level: usize,
        text: &mut Option<TextRenderer>,
    ) -> Result<&mut Edited, BufferError> {
        let searches = layer.retouches.iter().any(
            |retouch| matches!(retouch, Retouch::Copy(copy) if copy.source == CopySource::Matching),
        );
        if self.edited.len() > MAX_LEVELS {
            self.edited
                .retain(|other, _| *other == level || *other == 0);
        }
        let known = self.edited.remove(&level);
        let edited = if searches && level > 0 {
            // At another size, healing could find another place to copy from.
            match known.filter(|known| known.retouches == layer.retouches) {
                Some(known) => known,
                None => {
                    let full = Arc::clone(&self.edit(layer, 0, text)?.pixels);
                    let small = (0..level).fold(full, |pixels, _| Arc::new(halved(&pixels)));
                    Edited {
                        retouches: layer.retouches.clone(),
                        pixels: small,
                        before_newest: None,
                        cut: None,
                        finished: None,
                    }
                }
            }
        } else {
            let mut edited = match known.and_then(|known| known.up_to(&layer.retouches)) {
                Some(known) => known,
                None => Edited {
                    retouches: Vec::new(),
                    pixels: self.original(level, text)?,
                    before_newest: None,
                    cut: None,
                    finished: None,
                },
            };
            if edited.retouches.len() < layer.retouches.len() {
                let scale = self.scale(level, text)?;
                edited.add(&layer.retouches, scale)?;
            }
            edited
        };
        Ok(self.edited.entry(level).insert_entry(edited).into_mut())
    }

    /// How much smaller a level is than the full size.
    fn scale(
        &mut self,
        level: usize,
        text: &mut Option<TextRenderer>,
    ) -> Result<Point, BufferError> {
        let (full, size) = (self.size(0, text)?, self.size(level, text)?);
        Ok(Point::new(
            size.width as f32 / full.width as f32,
            size.height as f32 / full.height as f32,
        ))
    }

    /// Applies everything else. `needed` is the part that will be drawn, or everything.
    ///
    /// `None` when nothing of the layer lies in that part.
    pub fn finish(
        &mut self,
        layer: &Layer,
        is_revealed: bool,
        level: usize,
        needed: Option<PixelArea>,
        text: &mut Option<TextRenderer>,
    ) -> Result<Option<&mut Finished>, BufferError> {
        let scale = self.scale(level, text)?;
        let is_drawn = !matches!(self.content, LayerContent::Image(_));
        let edited = self.edit(layer, level, text)?;
        let extent = Extent::new(layer, scale, edited.pixels.size(), is_drawn);
        let wanted = needed.map_or(extent.all, |needed| needed.intersection(extent.all));
        if wanted.is_empty() {
            return Ok(None);
        }
        let is_current = edited
            .finished
            .as_ref()
            .is_some_and(|finished| finished.is_current(layer, is_revealed, wanted));
        if !is_current {
            let size = extent.all.size();
            let is_small = u64::from(size.width) * u64::from(size.height) <= SMALL;
            let usable = if is_small {
                extent.all
            } else {
                wanted.expanded(SLACK).intersection(extent.all)
            };
            edited.cut_out(layer, mean(scale))?;
            edited.finished = Some(finish(layer, is_revealed, edited, scale, &extent, usable)?);
        }
        Ok(edited.finished.as_mut())
    }
}

impl Edited {
    /// Brings the shape of the mask up to date.
    fn cut_out(&mut self, layer: &Layer, scale: f32) -> Result<(), BufferError> {
        let mask = layer.mask.as_ref().filter(|mask| mask.enabled);
        // A mask that is only turned off keeps what has been worked out.
        if let Some(mask) = mask
            && let Some(shape) = &mask.shape
        {
            let known = self.cut.take();
            self.cut = Some(match known {
                Some(cut) if cut.is_for(shape, mask.edges) => cut,
                known => Cut::new(known, &self.pixels, shape, mask.edges, scale)?,
            });
        }
        Ok(())
    }

    /// Without the newest retouch if that one has changed. `None` if older ones have as well.
    fn up_to(mut self, retouches: &[Retouch]) -> Option<Self> {
        if retouches.starts_with(&self.retouches) {
            return Some(self);
        }
        self.retouches.pop();
        self.cut = None;
        self.finished = None;
        let (area, before) = self.before_newest.take()?;
        if !retouches.starts_with(&self.retouches) {
            return None;
        }
        let width = self.pixels.size().width as usize;
        let stride = before.size().width as usize;
        let rows = Arc::make_mut(&mut self.pixels)
            .pixels_mut()
            .chunks_mut(width)
            .skip(area.top as usize);
        for (row, before) in rows.zip(before.pixels().chunks(stride)) {
            row[area.columns()].copy_from_slice(before);
        }
        Some(self)
    }

    fn add(&mut self, retouches: &[Retouch], scale: Point) -> Result<(), BufferError> {
        let new = &retouches[self.retouches.len()..];
        let pixels = Arc::make_mut(&mut self.pixels);
        for (index, retouch) in new.iter().enumerate() {
            let retouch = retouch::scaled(retouch, scale);
            if index + 1 == new.len() {
                let area = retouch::bounds(&retouch, pixels.size());
                self.before_newest = if area.is_empty() {
                    Some((
                        PixelArea::whole(Size::new(1, 1)),
                        retouch::cropped(pixels, PixelArea::whole(Size::new(1, 1)))?,
                    ))
                } else {
                    Some((area, retouch::cropped(pixels, area)?))
                };
            }
            retouch::apply(pixels, &retouch)?;
        }
        self.retouches = retouches.to_vec();
        self.cut = None;
        self.finished = None;
        Ok(())
    }
}

/// How far a layer reaches beyond its content. In pixels of the level being worked on.
struct Extent {
    blur: f32,
    /// How far effects reach.
    effects: f32,
    content: PixelArea,
    all: PixelArea,
}

impl Extent {
    fn new(layer: &Layer, scale: Point, size: Size, is_drawn: bool) -> Self {
        let scale = mean(scale);
        let blur = layer.filters.blur.min(blur::MAX_DEVIATION) * scale;
        let outline = layer.effects.outline.as_ref();
        let shadow = layer.effects.shadow.as_ref();
        let effects = outline.map_or(0.0, |o| effects::outline_width(o, scale) + 1.0)
            + shadow.map_or(0.0, |s| effects::shadow_deviation(s, scale) * 3.0 + 1.0);
        // Images keep their hard edges, but anything drawn needs room for its blur to spread.
        let content = PixelArea::whole(size).expanded(if is_drawn { blur * 3.0 } else { 0.0 });
        Self {
            blur,
            effects,
            content,
            all: content.expanded(effects),
        }
    }
}

fn mean(scale: Point) -> f32 {
    (scale.x + scale.y) / 2.0
}

fn finish(
    layer: &Layer,
    is_revealed: bool,
    edited: &Edited,
    scale: Point,
    extent: &Extent,
    usable: PixelArea,
) -> Result<Finished, BufferError> {
    let mean = mean(scale);
    let sharpen_reach = if layer.filters.sharpen > 0.0 {
        blur::SHARPEN_DEVIATION * mean * 3.0 + 1.0
    } else {
        0.0
    };
    let reach = extent.blur * 3.0 + sharpen_reach + extent.effects;
    let mut area = usable.expanded(reach).intersection(extent.content);
    let mask = layer.mask.as_ref().filter(|mask| mask.enabled);
    let mask =
        mask.filter(|mask| mask.shape.is_some() || mask.starts_hidden || !mask.strokes.is_empty());
    let content = &edited.pixels;
    let is_untouched = area == PixelArea::whole(content.size())
        && mask.is_none()
        && layer.adjustments.is_neutral()
        && layer.filters.is_neutral()
        && layer.levels == Levels::default()
        && layer.curves == Curves::default();
    let mut pixels = if is_untouched {
        Arc::clone(content)
    } else {
        let cut = edited.cut.as_ref();
        let cut = cut.filter(|_| mask.is_some_and(|mask| mask.shape.is_some()));
        let shape = cut.map(|cut| &*cut.visible);
        let mut visibility = mask.map(|mask| retouch::visibility(mask, shape, area, scale));
        if is_revealed {
            for share in visibility.iter_mut().flatten() {
                *share = share.max(HINT);
            }
        }
        let mut pixels = match cut.and_then(|cut| Some((cut.colors.as_ref()?, &cut.visible))) {
            Some((colors, shape)) => {
                let mut pixels = retouch::cropped(colors, area)?;
                if let Some(visibility) = &visibility
                    && (is_revealed || mask.is_some_and(|mask| !mask.strokes.is_empty()))
                {
                    let original = retouch::cropped(content, area)?;
                    retouch::restore_colors(&mut pixels, &original, shape, area, visibility);
                }
                pixels
            }
            None => retouch::cropped(content, area)?,
        };
        adjust::apply(&mut pixels, &layer.adjustments);
        adjust::apply_tones(&mut pixels, &layer.levels, &layer.curves);
        if layer.filters.grayscale {
            adjust::grayscale(&mut pixels);
        }
        if layer.filters.invert {
            adjust::invert(&mut pixels);
        }
        blur::blur(&mut pixels, extent.blur)?;
        blur::sharpen(&mut pixels, layer.filters.sharpen, mean)?;
        if let Some(visibility) = visibility {
            retouch::hide(&mut pixels, &visibility);
        }
        Arc::new(pixels)
    };
    if extent.effects > 0.0 {
        let wider = area.expanded(extent.effects).intersection(extent.all);
        let mut larger = retouch::cropped(&pixels, wider.moved(-area.left, -area.top))?;
        if let Some(outline) = &layer.effects.outline {
            let width = effects::outline_width(outline, mean);
            effects::draw_outline(&mut larger, width, outline.color);
        }
        pixels = Arc::new(larger);
        area = wider;
    }
    let shadow = match &layer.effects.shadow {
        Some(shadow) => {
            let deviation = effects::shadow_deviation(shadow, mean);
            let pixels = effects::shadow(&pixels, deviation, shadow.color)?;
            Some(Raster::new(Arc::new(pixels)))
        }
        None => None,
    };
    Ok(Finished {
        adjustments: layer.adjustments,
        levels: layer.levels,
        curves: layer.curves.clone(),
        filters: layer.filters,
        effects: layer.effects,
        mask: layer.mask.clone(),
        is_revealed,
        usable,
        area,
        raster: Raster::new(pixels),
        shadow,
    })
}
