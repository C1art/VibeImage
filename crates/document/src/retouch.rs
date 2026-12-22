use std::sync::Arc;

use pixels::Rgba8;
use serde::{Deserialize, Serialize};

use crate::{Point, layer::color};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeMode {
    Paint,
    Erase,
}

/// One movement of the brush or eraser, in content pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub mode: StrokeMode,
    pub points: Vec<Point>,
    pub diameter: f32,
    /// 1 is a crisp edge, 0 fades from the center.
    pub hardness: f32,
    /// For painting; its alpha applies to the stroke as a whole.
    #[serde(with = "color")]
    pub color: Rgba8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionShape {
    Rectangle,
    Ellipse,
}

/// An area on the canvas, seen from a layer: `corners` are in content pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub shape: RegionShape,
    /// Clockwise from the top left as seen on the canvas.
    pub corners: [Point; 4],
}

/// A change painted over a layer's content, which itself stays untouched.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retouch {
    Stroke(Arc<Stroke>),
    /// Makes an area transparent.
    Clear(Region),
    /// Makes everything but an area transparent.
    Keep(Region),
}

/// Hides parts of a layer. Strokes that paint reveal, strokes that erase hide.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mask {
    pub enabled: bool,
    /// Whether the layer starts out hidden instead of visible.
    pub starts_hidden: bool,
    pub strokes: Vec<Arc<Stroke>>,
}
