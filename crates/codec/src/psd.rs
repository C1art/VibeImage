//! Reads the flattened image that Photoshop stores next to the layers.

use pixels::{PixelBuffer, Size};

use crate::CodecError;

const SIGNATURE: &[u8] = b"8BPS";
const ICC_RESOURCE: u16 = 1039;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Gray,
    Indexed,
    Rgb,
    Cmyk,
}

impl Mode {
    const fn channels(self) -> usize {
        match self {
            Self::Gray | Self::Indexed => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], CodecError> {
        let (taken, rest) = self.rest.split_at_checked(length).ok_or_else(truncated)?;
        self.rest = rest;
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16, CodecError> {
        Ok(u16::from_be_bytes([self.take(1)?[0], self.take(1)?[0]]))
    }

    fn u32(&mut self) -> Result<u32, CodecError> {
        Ok(u32::from(self.u16()?) << 16 | u32::from(self.u16()?))
    }

    /// A part that starts with its length.
    fn section(&mut self, long_length: bool) -> Result<&'a [u8], CodecError> {
        if long_length && self.u32()? != 0 {
            return Err(CodecError::TooLarge);
        }
        let length = self.u32()? as usize;
        self.take(length)
    }
}

pub(crate) fn detect(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

/// Returns the pixels and the ICC profile that they need.
pub(crate) fn decode(
    bytes: &[u8],
    check_size: impl Fn(Size) -> Result<(), CodecError>,
) -> Result<(PixelBuffer, Option<Vec<u8>>), CodecError> {
    let mut reader = Reader { rest: bytes };
    reader.take(SIGNATURE.len())?;
    let is_large_format = reader.u16()? == 2;
    reader.take(6)?;
    let channels = usize::from(reader.u16()?);
    let height = reader.u32()?;
    let width = reader.u32()?;
    let depth = reader.u16()?;
    let mode = match reader.u16()? {
        1 | 8 => Mode::Gray,
        2 => Mode::Indexed,
        3 => Mode::Rgb,
        4 => Mode::Cmyk,
        _ => return Err(unsupported("color mode")),
    };
    let size = Size::new(width, height);
    check_size(size)?;
    if !matches!(depth, 8 | 16) {
        return Err(unsupported("color depth"));
    }
    if channels < mode.channels() || size.is_empty() {
        return Err(CodecError::Corrupt("there is no image in it".into()));
    }
    let palette = reader.section(false)?;
    let icc = icc_profile(reader.section(false)?).filter(|_| mode == Mode::Rgb);
    let layers = reader.section(is_large_format)?;
    let has_alpha = channels > mode.channels() && first_extra_is_alpha(layers, is_large_format);

    let used = mode.channels() + usize::from(has_alpha);
    let planes = read_planes(&mut reader, size, channels, used, depth, is_large_format)?;
    let count = width as usize * height as usize;
    let mut pixels = vec![0; count * 4];
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let value = |channel: usize| planes[channel][index];
        let [r, g, b] = match mode {
            Mode::Gray => [value(0); 3],
            // The palette lists all reds first, then all greens and all blues.
            Mode::Indexed => [0, 256, 512].map(|start| {
                let place = start + usize::from(value(0));
                palette.get(place).copied().unwrap_or(0)
            }),
            Mode::Rgb => [value(0), value(1), value(2)],
            // Stored inverted, so that 255 means no ink.
            Mode::Cmyk => {
                [0, 1, 2].map(|ink| (u16::from(value(ink)) * u16::from(value(3)) / 255) as u8)
            }
        };
        let alpha = if has_alpha { value(used - 1) } else { 255 };
        let [r, g, b] = [r, g, b].map(|color| remove_white(color, alpha));
        *pixel = [r, g, b, alpha];
    }
    Ok((PixelBuffer::from_rgba(size, pixels)?, icc))
}

/// Photoshop blends transparent areas of the flattened image with white.
fn remove_white(color: u8, alpha: u8) -> u8 {
    match alpha {
        0 => 0,
        255 => color,
        _ => {
            let missing = i32::from(255 - alpha);
            ((i32::from(color) - missing).max(0) * 255 / i32::from(alpha)).min(255) as u8
        }
    }
}

/// A negative number of layers marks the first extra channel as transparency. Otherwise it is a
/// saved selection.
fn first_extra_is_alpha(layers: &[u8], is_large_format: bool) -> bool {
    let count_at = if is_large_format { 8 } else { 4 };
    layers.get(count_at).is_some_and(|high| high & 0x80 != 0)
}

fn icc_profile(resources: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader { rest: resources };
    loop {
        reader.take(4).ok()?;
        let id = reader.u16().ok()?;
        let name_length = usize::from(reader.take(1).ok()?[0]);
        // Names and data are padded to an even length.
        reader.take(name_length + (name_length + 1) % 2).ok()?;
        let data = reader.section(false).ok()?;
        if id == ICC_RESOURCE {
            return Some(data.to_owned());
        }
        reader.take(data.len() % 2).ok()?;
    }
}

/// Reads the first `used` channels, reduced to 8 bits.
fn read_planes(
    reader: &mut Reader<'_>,
    size: Size,
    channels: usize,
    used: usize,
    depth: u16,
    is_large_format: bool,
) -> Result<Vec<Vec<u8>>, CodecError> {
    let bytes_per_value = usize::from(depth / 8);
    let row_length = size.width as usize * bytes_per_value;
    let height = size.height as usize;
    let to_8_bits = |row: &[u8], plane: &mut Vec<u8>| {
        plane.extend(row.iter().step_by(bytes_per_value));
    };
    let new_plane = || Vec::with_capacity(size.width as usize * height);
    match reader.u16()? {
        0 => (0..used)
            .map(|_| {
                let mut plane = new_plane();
                to_8_bits(reader.take(row_length * height)?, &mut plane);
                Ok(plane)
            })
            .collect(),
        1 => {
            let entry = if is_large_format { 4 } else { 2 };
            let lengths = reader.take(height * channels * entry)?;
            let mut lengths = lengths.chunks_exact(entry).map(|bytes| {
                bytes
                    .iter()
                    .fold(0, |length, byte| length << 8 | usize::from(*byte))
            });
            let mut row = Vec::with_capacity(row_length);
            (0..used)
                .map(|_| {
                    let mut plane = new_plane();
                    for length in lengths.by_ref().take(height) {
                        // Two bytes describe at most 128 values. Without this, tiny files could
                        // claim to be huge images.
                        if length * 64 < row_length {
                            return Err(truncated());
                        }
                        unpack_row(reader.take(length)?, row_length, &mut row);
                        to_8_bits(&row, &mut plane);
                    }
                    Ok(plane)
                })
                .collect()
        }
        _ => Err(unsupported("compression")),
    }
}

/// Expands run-length encoding. Always yields exactly `length` bytes.
fn unpack_row(mut packed: &[u8], length: usize, row: &mut Vec<u8>) {
    row.clear();
    while let Some((&header, rest)) = packed.split_first() {
        if row.len() >= length {
            break;
        }
        packed = rest;
        let header = header.cast_signed();
        if header >= 0 {
            let count = (header as usize + 1).min(packed.len());
            row.extend_from_slice(&packed[..count]);
            packed = &packed[count..];
        } else if header != -128 {
            let Some((&value, rest)) = packed.split_first() else {
                break;
            };
            row.extend(std::iter::repeat_n(
                value,
                1 + usize::from(header.unsigned_abs()),
            ));
            packed = rest;
        }
    }
    row.resize(length, 0);
}

fn truncated() -> CodecError {
    CodecError::Corrupt("the file ends too early".into())
}

fn unsupported(what: &str) -> CodecError {
    CodecError::Corrupt(format!("this Photoshop {what} isn't supported"))
}

#[cfg(test)]
mod tests {
    use pixels::Rgba8;

    use super::*;

    fn file(channels: u16, mode: u16, layers: &[u8], image: &[u8]) -> Vec<u8> {
        let mut file = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        file.extend(channels.to_be_bytes());
        file.extend([0, 0, 0, 1, 0, 0, 0, 3]); // One row of three pixels
        file.extend([0, 8]);
        file.extend(mode.to_be_bytes());
        file.extend([0; 8]);
        file.extend((layers.len() as u32).to_be_bytes());
        file.extend(layers);
        file.extend(image);
        file
    }

    #[test]
    fn reads_packed_rows_with_transparency() {
        let has_alpha = [0, 0, 0, 2, 0xff, 0xff];
        let image = [
            &[0, 1, 0, 2, 0, 2, 0, 4, 0, 4][..], // Row lengths
            &[0xfe, 255],                        // Red: 255 three times
            &[0xfe, 0],
            &[2, 0, 127, 255], // Blue: three different values
            &[2, 255, 128, 0], // Alpha
        ]
        .concat();
        let (pixels, _) = decode(&file(4, 3, &has_alpha, &image), |_| Ok(())).unwrap();
        assert_eq!(pixels.get(0, 0), Some(Rgba8([255, 0, 0, 255])));
        // White was mixed in where it is half transparent.
        assert_eq!(pixels.get(1, 0), Some(Rgba8([255, 0, 0, 128])));
        assert_eq!(pixels.get(2, 0), Some(Rgba8([0, 0, 0, 0])));
    }

    #[test]
    fn damaged_files_are_errors() {
        let good = file(3, 3, &[], &[0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert!(decode(&good, |_| Ok(())).is_ok());
        for length in 0..good.len() {
            assert!(decode(&good[..length], |_| Ok(())).is_err(), "{length}");
        }
    }

    #[test]
    fn tiny_files_can_not_claim_to_be_huge() {
        let mut huge = file(3, 3, &[], &[0, 1, 0, 0, 0, 0, 0, 0]);
        huge[18..22].copy_from_slice(&100_000_u32.to_be_bytes());
        assert!(decode(&huge, |_| Ok(())).is_err());
    }
}
