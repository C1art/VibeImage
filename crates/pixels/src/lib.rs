//! Shared pixel buffer, color and geometry types.

mod buffer;
mod geometry;

pub use buffer::{BufferError, PixelBuffer, Rgba8};
pub use geometry::{QuarterTurn, Size};
