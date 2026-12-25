use std::fmt;

use rayon::prelude::*;

use crate::{QuarterTurn, Size};

/// sRGB color with straight alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba8(pub [u8; 4]);

/// Images are turned in squares of this size, because walking down whole columns would miss the
/// processor's cache at every step.
const BLOCK: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferError {
    TooLarge(Size),
    LengthMismatch { expected: usize, actual: usize },
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(size) => {
                write!(f, "{}x{} pixels is too large", size.width, size.height)
            }
            Self::LengthMismatch { expected, actual } => {
                write!(f, "expected {expected} bytes of pixels, got {actual}")
            }
        }
    }
}

impl std::error::Error for BufferError {}

/// Tightly packed sRGB RGBA8 pixels with straight alpha.
#[derive(Clone, PartialEq, Eq)]
pub struct PixelBuffer {
    size: Size,
    data: Vec<u8>,
}

impl fmt::Debug for PixelBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PixelBuffer")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl PixelBuffer {
    pub fn from_rgba(size: Size, data: Vec<u8>) -> Result<Self, BufferError> {
        let expected = size.rgba_len().ok_or(BufferError::TooLarge(size))?;
        if data.len() != expected {
            return Err(BufferError::LengthMismatch {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self { size, data })
    }

    pub fn filled(size: Size, color: Rgba8) -> Result<Self, BufferError> {
        let len = size.rgba_len().ok_or(BufferError::TooLarge(size))?;
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| BufferError::TooLarge(size))?;
        data.resize(len, 0);
        if color != Rgba8::default() {
            data.as_chunks_mut::<4>().0.fill(color.0);
        }
        Ok(Self { size, data })
    }

    /// Opaque pixels from red, green and blue.
    pub fn from_rgb(size: Size, data: &[u8]) -> Result<Self, BufferError> {
        let expected = size.rgba_len().ok_or(BufferError::TooLarge(size))? / 4 * 3;
        if data.len() != expected {
            return Err(BufferError::LengthMismatch {
                expected,
                actual: data.len(),
            });
        }
        let mut image = Self::filled(size, Rgba8::default())?;
        let row = (size.width as usize).max(1);
        image
            .pixels_mut()
            .par_chunks_mut(row)
            .zip(data.as_chunks().0.par_chunks(row))
            .for_each(|(target, source)| {
                for (target, &[r, g, b]) in target.iter_mut().zip(source) {
                    *target = [r, g, b, u8::MAX];
                }
            });
        Ok(image)
    }

    pub const fn size(&self) -> Size {
        self.size
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.data
    }

    pub fn pixels(&self) -> &[[u8; 4]] {
        self.data.as_chunks().0
    }

    pub fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        self.data.as_chunks_mut().0
    }

    /// `None` when the position is outside the image.
    pub fn get(&self, x: u32, y: u32) -> Option<Rgba8> {
        if x >= self.size.width || y >= self.size.height {
            return None;
        }
        let index = y as usize * self.size.width as usize + x as usize;
        self.pixels().get(index).copied().map(Rgba8)
    }

    pub fn is_opaque(&self) -> bool {
        self.pixels()
            .par_chunks(BLOCK * BLOCK)
            .all(|pixels| pixels.iter().all(|pixel| pixel[3] == u8::MAX))
    }

    pub fn rotated(&self, turn: QuarterTurn) -> Self {
        let Size { width, height } = self.size;
        let (w, h) = (width as usize, height as usize);
        match turn {
            QuarterTurn::None => self.clone(),
            QuarterTurn::Half => self.remapped(self.size, |x, y| (w - 1 - x, h - 1 - y)),
            QuarterTurn::Quarter => self.remapped(self.size.transposed(), |x, y| (y, h - 1 - x)),
            QuarterTurn::ThreeQuarters => {
                self.remapped(self.size.transposed(), |x, y| (w - 1 - y, x))
            }
        }
    }

    pub fn flipped_horizontally(&self) -> Self {
        let w = self.size.width as usize;
        self.remapped(self.size, |x, y| (w - 1 - x, y))
    }

    pub fn flipped_vertically(&self) -> Self {
        let h = self.size.height as usize;
        self.remapped(self.size, |x, y| (x, h - 1 - y))
    }

    /// Builds an image of `size` by looking up, for every target position, its source position.
    fn remapped(&self, size: Size, source: impl Fn(usize, usize) -> (usize, usize) + Sync) -> Self {
        let pixels = self.pixels();
        let stride = self.size.width as usize;
        let mut data = vec![0; self.data.len()];
        let width = size.width as usize;
        data.as_chunks_mut::<4>()
            .0
            .par_chunks_mut((width * BLOCK).max(1))
            .enumerate()
            .for_each(|(strip, target)| {
                for left in (0..width).step_by(BLOCK) {
                    let right = (left + BLOCK).min(width);
                    for (row, target) in target.chunks_mut(width).enumerate() {
                        for (x, target) in (left..right).zip(&mut target[left..right]) {
                            let (sx, sy) = source(x, strip * BLOCK + row);
                            *target = pixels[sy * stride + sx];
                        }
                    }
                }
            });
        Self { size, data }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x2 image whose red channel counts up from 0 in reading order.
    fn numbered() -> PixelBuffer {
        let data = (0..6).flat_map(|n| [n, 0, 0, 255]).collect();
        PixelBuffer::from_rgba(Size::new(3, 2), data).unwrap()
    }

    fn reds(image: &PixelBuffer) -> Vec<u8> {
        image.pixels().iter().map(|p| p[0]).collect()
    }

    #[test]
    fn quarter_turns_are_clockwise() {
        let turned = numbered().rotated(QuarterTurn::Quarter);
        assert_eq!(turned.size(), Size::new(2, 3));
        assert_eq!(reds(&turned), [3, 0, 4, 1, 5, 2]);

        let turned = numbered().rotated(QuarterTurn::ThreeQuarters);
        assert_eq!(reds(&turned), [2, 5, 1, 4, 0, 3]);
        assert_eq!(
            reds(&numbered().rotated(QuarterTurn::Half)),
            [5, 4, 3, 2, 1, 0]
        );
    }

    #[test]
    fn flips_mirror_the_named_axis() {
        assert_eq!(reds(&numbered().flipped_horizontally()), [2, 1, 0, 5, 4, 3]);
        assert_eq!(reds(&numbered().flipped_vertically()), [3, 4, 5, 0, 1, 2]);
    }

    #[test]
    fn mismatched_length_is_rejected() {
        assert!(PixelBuffer::from_rgba(Size::new(2, 2), vec![0; 15]).is_err());
    }
}
