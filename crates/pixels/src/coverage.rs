use std::fmt;

use crate::{BufferError, Size};

/// How much of every pixel counts, from 0 to 255.
#[derive(Clone, PartialEq, Eq)]
pub struct Coverage {
    size: Size,
    values: Vec<u8>,
}

impl fmt::Debug for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Coverage")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Coverage {
    pub fn new(size: Size, values: Vec<u8>) -> Result<Self, BufferError> {
        let expected = size.rgba_len().ok_or(BufferError::TooLarge(size))? / 4;
        if values.len() != expected {
            return Err(BufferError::LengthMismatch {
                expected,
                actual: values.len(),
            });
        }
        Ok(Self { size, values })
    }

    pub const fn size(&self) -> Size {
        self.size
    }

    pub fn values(&self) -> &[u8] {
        &self.values
    }
}
