use std::sync::Arc;

use pixels::{Coverage, Rgba8};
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
    /// The stroke has no effect outside of this area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Region>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionShape {
    Rectangle,
    Ellipse,
    /// Closed outlines, from 0 to 1 across the region. Where they overlap, an even number of
    /// them leaves a hole.
    Outlines(Arc<Vec<Vec<Point>>>),
}

/// An area on the canvas, seen from a layer: `corners` are in content pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    Copy(Arc<CopyStroke>),
    /// Paints an area evenly.
    Fill {
        region: Region,
        #[serde(with = "color")]
        color: Rgba8,
    },
    /// Makes an area unrecognizable.
    Obscure {
        region: Region,
        how: Obscure,
    },
}

/// Lengths are in content pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obscure {
    /// Squares of this size.
    Pixelate(f32),
    /// Standard deviation.
    Blur(f32),
}

/// A stroke that paints with other parts of the same layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopyStroke {
    pub stroke: Stroke,
    pub source: CopySource,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopySource {
    /// Copies from this far away, in content pixels.
    Offset(Point),
    /// Finds a matching place nearby and blends it in with its new surroundings.
    Matching,
}

/// How the edges of a mask's shape differ from what was found. Lengths are in content pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaskEdges {
    /// How far they move outward, or inward if negative.
    pub shift: f32,
    pub softness: f32,
    /// Whether soft edges lose the colors of what used to be behind them.
    pub cleans_colors: bool,
}

/// Hides parts of a layer. Strokes that paint reveal, strokes that erase hide.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mask {
    pub enabled: bool,
    /// Whether the layer starts out hidden instead of visible.
    pub starts_hidden: bool,
    /// What is visible to start with instead, stretched over the content. Projects store it as
    /// one of their images.
    #[serde(skip)]
    pub shape: Option<Arc<Coverage>>,
    /// Changes the shape, but not the strokes.
    pub edges: MaskEdges,
    pub strokes: Vec<Arc<Stroke>>,
}
