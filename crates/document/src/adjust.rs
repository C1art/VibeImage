use serde::{Deserialize, Serialize};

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
