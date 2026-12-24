//! Turns a document into final pixels on the CPU.

mod adjust;
mod area;
mod backdrop;
mod blend;
mod blur;
mod composer;
mod cut;
mod effects;
mod layer;
mod outline;
mod raster;
mod region;
mod repair;
mod retouch;
mod select;
mod shape;
mod text;

pub use adjust::Curve;
pub use area::PixelArea;
pub use composer::{Composer, scaled_canvas};
pub use select::similar_area;
