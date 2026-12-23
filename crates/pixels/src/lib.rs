//! Shared pixel buffer, color and geometry types.

mod buffer;
mod coverage;
mod geometry;

pub use buffer::{BufferError, PixelBuffer, Rgba8};
pub use coverage::Coverage;
pub use geometry::{QuarterTurn, Size};
