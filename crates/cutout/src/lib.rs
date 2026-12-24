//! Tells the subject of an image from its background.
//!
//! The result says how much of every pixel belongs to the subject.

mod model;
mod plain;
mod quantized;
mod refine;

use std::fmt;

use pixels::BufferError;

pub use model::{Model, SILUETA};
pub use plain::{PlainOptions, find_on_plain};

#[derive(Debug)]
pub enum CutoutError {
    /// The model file can't be used.
    Model(String),
    Buffer(BufferError),
}

impl fmt::Display for CutoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model(reason) => write!(f, "{reason}"),
            Self::Buffer(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CutoutError {}

impl From<BufferError> for CutoutError {
    fn from(error: BufferError) -> Self {
        Self::Buffer(error)
    }
}
