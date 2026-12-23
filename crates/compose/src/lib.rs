//! Turns a document into final pixels on the CPU.

mod adjust;
mod blend;
mod blur;
mod composer;
mod outline;
mod raster;
mod repair;
mod retouch;
mod select;
mod shape;
mod text;

pub use adjust::Curve;
pub use composer::Composer;
pub use select::similar_area;
