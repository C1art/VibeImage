//! Turns a document into final pixels on the CPU.

mod adjust;
mod blend;
mod blur;
mod composer;
mod raster;
mod retouch;
mod shape;
mod text;

pub use composer::Composer;
