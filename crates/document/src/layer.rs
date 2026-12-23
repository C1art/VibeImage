use std::sync::Arc;

use pixels::{PixelBuffer, Rgba8, Size};
use serde::{Deserialize, Serialize};

use crate::{Adjustments, Curves, Effects, Filters, Levels, Mask, Retouch, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerId(pub(crate) u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    HardLight,
    SoftLight,
    ColorDodge,
    ColorBurn,
    Difference,
}

impl BlendMode {
    pub const ALL: [Self; 11] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::HardLight,
        Self::SoftLight,
        Self::ColorDodge,
        Self::ColorBurn,
        Self::Difference,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextContent {
    pub text: String,
    /// Falls back to another font when it isn't installed.
    pub font: String,
    pub size: f32,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(with = "color")]
    pub color: Rgba8,
    #[serde(default)]
    pub alignment: Alignment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    /// From the top left to the bottom right corner of the content.
    Line,
    /// Like a line, with its head at the bottom right.
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeContent {
    pub kind: ShapeKind,
    #[serde(with = "size")]
    pub size: Size,
    #[serde(with = "color")]
    pub color: Rgba8,
    /// Outline width; `None` fills the shape. Lines and arrows need a width.
    pub stroke_width: Option<f32>,
    /// Rounds the corners of rectangles.
    #[serde(default)]
    pub corner_radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerContent {
    Image(Arc<PixelBuffer>),
    /// Holds only what is painted on it.
    Paint(Size),
    Text(TextContent),
    Shape(ShapeContent),
}

impl LayerContent {
    /// `None` for text, whose size is known only after layout.
    pub fn size(&self) -> Option<Size> {
        match self {
            Self::Image(pixels) => Some(pixels.size()),
            Self::Paint(size) => Some(*size),
            Self::Text(_) => None,
            Self::Shape(shape) => Some(shape.size),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub(crate) id: LayerId,
    pub name: String,
    pub visible: bool,
    /// From 0 to 1.
    pub opacity: f32,
    pub blend: BlendMode,
    pub transform: Transform,
    pub content: LayerContent,
    pub retouches: Vec<Retouch>,
    pub adjustments: Adjustments,
    pub levels: Levels,
    pub curves: Curves,
    pub filters: Filters,
    pub effects: Effects,
    pub mask: Option<Mask>,
}

impl Layer {
    pub const fn id(&self) -> LayerId {
        self.id
    }
}

pub(crate) mod color {
    use pixels::Rgba8;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(color: &Rgba8, serializer: S) -> Result<S::Ok, S::Error> {
        color.0.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Rgba8, D::Error> {
        <[u8; 4]>::deserialize(deserializer).map(Rgba8)
    }
}

pub(crate) mod size {
    use pixels::Size;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(size: &Size, serializer: S) -> Result<S::Ok, S::Error> {
        (size.width, size.height).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Size, D::Error> {
        <(u32, u32)>::deserialize(deserializer).map(|(width, height)| Size::new(width, height))
    }
}
