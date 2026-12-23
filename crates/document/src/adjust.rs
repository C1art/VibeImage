use pixels::Rgba8;
use serde::{Deserialize, Serialize};

use crate::{Point, layer::color};

/// Tone and color changes. Everything ranges from -1 to 1, and 0 changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjustments {
    pub brightness: f32,
    pub contrast: f32,
    /// One unit is two stops.
    pub exposure: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    /// Positive is warmer.
    pub temperature: f32,
    /// Positive is more magenta.
    pub tint: f32,
}

impl Adjustments {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    /// Standard deviation in content pixels.
    pub blur: f32,
    /// From 0 to 1.
    pub sharpen: f32,
    pub grayscale: bool,
    pub invert: bool,
}

impl Filters {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }
}

/// Drawn behind a layer, following its visible outline. Lengths are in content pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub outline: Option<Outline>,
    pub shadow: Option<Shadow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub width: f32,
    #[serde(with = "color")]
    pub color: Rgba8,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    /// Grows with the layer, but its direction stays the same on the canvas.
    pub offset: Point,
    /// Standard deviation.
    pub blur: f32,
    #[serde(with = "color")]
    pub color: Rgba8,
}

/// Which brightness becomes black, middle gray and white. Positions range from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Levels {
    pub black: f32,
    pub white: f32,
    /// Above 1 brightens the middle, below 1 darkens it.
    pub gamma: f32,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        }
    }
}

/// Free-form tone changes: points from old to new brightness, sorted, from 0 to 1.
///
/// Fewer than two points change nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub all: Vec<Point>,
    pub red: Vec<Point>,
    pub green: Vec<Point>,
    pub blue: Vec<Point>,
}
