//! Project files: a header, a JSON description, and the images as PNG data.

use std::sync::Arc;

use codec::{EncodeOptions, Format, Metadata};
use pixels::{PixelBuffer, Size};
use serde::{Deserialize, Serialize};

use crate::{
    Adjustments, BlendMode, Curves, Document, DocumentError, Effects, Filters, Layer, LayerContent,
    LayerId, Levels, Mask, Retouch, ShapeContent, Stroke, StrokeMode, TextContent, Transform,
    layer::size,
};

pub const PROJECT_EXTENSION: &str = "vibe";

const MAGIC: &[u8; 8] = b"VIBEIMG\0";
/// 2: more kinds of retouches and blend modes, effects, and strokes limited to an area.
const CURRENT_VERSION: u32 = 2;
const MAX_SIDE: u32 = 65_535;

#[derive(Serialize, Deserialize)]
struct Manifest {
    #[serde(with = "size")]
    canvas: Size,
    layers: Vec<StoredLayer>,
    /// Length of each image, in the order they follow.
    images: Vec<u64>,
}

#[derive(Serialize, Deserialize)]
struct StoredLayer {
    name: String,
    #[serde(default = "visible")]
    visible: bool,
    #[serde(default = "opaque")]
    opacity: f32,
    #[serde(default)]
    blend: BlendMode,
    transform: Transform,
    content: StoredContent,
    #[serde(default)]
    retouches: Vec<Retouch>,
    #[serde(default)]
    adjustments: Adjustments,
    #[serde(default)]
    levels: Levels,
    #[serde(default)]
    curves: Curves,
    #[serde(default)]
    filters: Filters,
    #[serde(default)]
    effects: Effects,
    #[serde(default)]
    mask: Option<Mask>,
}

const fn visible() -> bool {
    true
}

const fn opaque() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredContent {
    /// Index into the images.
    Image(usize),
    Paint(#[serde(with = "size")] Size),
    Text(TextContent),
    Shape(ShapeContent),
}

pub fn write_project(document: &Document) -> Result<Vec<u8>, DocumentError> {
    let mut images: Vec<&Arc<PixelBuffer>> = Vec::new();
    let layers = document
        .layers
        .iter()
        .map(|layer| StoredLayer {
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity,
            blend: layer.blend,
            transform: layer.transform,
            content: match &layer.content {
                LayerContent::Image(pixels) => {
                    // Duplicated layers share their pixels, in the file too.
                    let known = images.iter().position(|image| Arc::ptr_eq(image, pixels));
                    StoredContent::Image(known.unwrap_or_else(|| {
                        images.push(pixels);
                        images.len() - 1
                    }))
                }
                LayerContent::Paint(size) => StoredContent::Paint(*size),
                LayerContent::Text(text) => StoredContent::Text(text.clone()),
                LayerContent::Shape(shape) => StoredContent::Shape(*shape),
            },
            retouches: layer.retouches.clone(),
            adjustments: layer.adjustments,
            levels: layer.levels,
            curves: layer.curves.clone(),
            filters: layer.filters,
            effects: layer.effects,
            mask: layer.mask.clone(),
        })
        .collect();
    let options = EncodeOptions::new(Format::Png);
    let encoded = images
        .iter()
        .map(|image| codec::encode(image, &Metadata::default(), options))
        .collect::<Result<Vec<_>, _>>()?;

    let manifest = Manifest {
        canvas: document.canvas,
        layers,
        images: encoded.iter().map(|image| image.len() as u64).collect(),
    };
    let manifest = serde_json::to_vec(&manifest).map_err(damaged)?;
    let mut output = MAGIC.to_vec();
    output.extend(CURRENT_VERSION.to_le_bytes());
    output.extend((manifest.len() as u64).to_le_bytes());
    output.extend(manifest);
    output.extend(encoded.into_iter().flatten());
    Ok(output)
}

pub fn read_project(bytes: &[u8]) -> Result<Document, DocumentError> {
    let mut rest = bytes
        .strip_prefix(MAGIC)
        .ok_or(DocumentError::NotAProject)?;
    let version = u32::from_le_bytes(take_array(&mut rest)?);
    if version > CURRENT_VERSION {
        return Err(DocumentError::TooNew(version));
    }
    let manifest_length = u64::from_le_bytes(take_array(&mut rest)?);
    let mut manifest: Manifest =
        serde_json::from_slice(take(&mut rest, manifest_length)?).map_err(damaged)?;
    if version < 2 {
        manifest.layers.iter_mut().for_each(migrate_from_1);
    }
    check_size(manifest.canvas)?;

    let images = manifest
        .images
        .iter()
        .map(|&length| Ok(Arc::new(codec::decode(take(&mut rest, length)?)?.pixels)))
        .collect::<Result<Vec<_>, DocumentError>>()?;

    let next_id = manifest.layers.len() as u64;
    let layers = manifest
        .layers
        .into_iter()
        .zip(0..)
        .map(|(stored, id)| restore_layer(stored, LayerId(id), &images))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Document {
        canvas: manifest.canvas,
        layers,
        next_id,
    })
}

/// Version 1 stored an opacity for strokes that erase or belong to a mask, but ignored it.
fn migrate_from_1(layer: &mut StoredLayer) {
    let make_opaque = |stroke: &mut Arc<Stroke>| Arc::make_mut(stroke).color.0[3] = u8::MAX;
    for retouch in &mut layer.retouches {
        if let Retouch::Stroke(stroke) = retouch
            && stroke.mode == StrokeMode::Erase
        {
            make_opaque(stroke);
        }
    }
    if let Some(mask) = &mut layer.mask {
        mask.strokes.iter_mut().for_each(make_opaque);
    }
}

fn restore_layer(
    stored: StoredLayer,
    id: LayerId,
    images: &[Arc<PixelBuffer>],
) -> Result<Layer, DocumentError> {
    let content = match stored.content {
        StoredContent::Image(index) => LayerContent::Image(Arc::clone(
            images
                .get(index)
                .ok_or_else(|| damaged("an image is missing"))?,
        )),
        StoredContent::Paint(size) => LayerContent::Paint(size),
        StoredContent::Text(text) => LayerContent::Text(text),
        StoredContent::Shape(shape) => LayerContent::Shape(shape),
    };
    if let Some(size) = content.size() {
        check_size(size)?;
    }
    Ok(Layer {
        id,
        name: stored.name,
        visible: stored.visible,
        opacity: stored.opacity.clamp(0.0, 1.0),
        blend: stored.blend,
        transform: stored.transform,
        content,
        retouches: stored.retouches,
        adjustments: stored.adjustments,
        levels: stored.levels,
        curves: stored.curves,
        filters: stored.filters,
        effects: stored.effects,
        mask: stored.mask,
    })
}

/// Sizes that aren't backed by actual pixels could otherwise claim any amount of memory.
pub(crate) fn check_size(size: Size) -> Result<(), DocumentError> {
    const MAX_PIXELS: u64 = 1 << 29;
    let is_reasonable = !size.is_empty()
        && size.width <= MAX_SIDE
        && size.height <= MAX_SIDE
        && u64::from(size.width) * u64::from(size.height) <= MAX_PIXELS;
    if is_reasonable {
        Ok(())
    } else {
        Err(damaged("unusable dimensions"))
    }
}

fn take<'a>(rest: &mut &'a [u8], length: u64) -> Result<&'a [u8], DocumentError> {
    let (taken, remaining) = usize::try_from(length)
        .ok()
        .and_then(|length| rest.split_at_checked(length))
        .ok_or_else(|| damaged("it ends too early"))?;
    *rest = remaining;
    Ok(taken)
}

fn take_array<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], DocumentError> {
    let (array, remaining) = rest
        .split_first_chunk()
        .ok_or_else(|| damaged("it ends too early"))?;
    *rest = remaining;
    Ok(*array)
}

fn damaged(reason: impl ToString) -> DocumentError {
    DocumentError::Damaged(reason.to_string())
}
