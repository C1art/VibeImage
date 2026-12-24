use std::{fs::File, io::Cursor, io::Read, panic, path::Path};

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use pixels::{PixelBuffer, Size};

use crate::{CodecError, Format, Metadata, Reorientation, color::convert_to_srgb, psd, svg};

const MAX_FILE_BYTES: u64 = 2 << 30;
const MAX_SIDE: u32 = 65_535;
const MAX_DECODE_BYTES: u64 = 2 << 30;

#[derive(Debug)]
pub struct DecodedImage {
    /// Upright, in sRGB.
    pub pixels: PixelBuffer,
    pub format: Format,
    pub metadata: Metadata,
}

pub(crate) fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    limits
}

/// Refuses images whose pixels would take an unreasonable amount of memory.
fn check_size(size: Size) -> Result<(), CodecError> {
    match size.rgba_len() {
        Some(length) if length as u64 <= MAX_DECODE_BYTES => Ok(()),
        _ => Err(CodecError::TooLarge),
    }
}

/// Reads a whole file, refusing ones too large to be a reasonable image.
pub fn read_file(path: &Path) -> Result<Vec<u8>, CodecError> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    if length > MAX_FILE_BYTES {
        return Err(CodecError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(length as usize);
    // The file may still be growing, so the limit also applies to the read itself.
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn decode_file(path: &Path) -> Result<DecodedImage, CodecError> {
    let bytes = read_file(path)?;
    let format = Format::identify(&bytes, path).ok_or(CodecError::UnknownFormat)?;
    decode_as(&bytes, format)
}

/// Decodes a still image, or the first frame of an animation.
pub fn decode(bytes: &[u8]) -> Result<DecodedImage, CodecError> {
    decode_as(
        bytes,
        Format::detect(bytes).ok_or(CodecError::UnknownFormat)?,
    )
}

/// Decodes a file whose format was already [identified](Format::identify).
pub fn decode_as(bytes: &[u8], format: Format) -> Result<DecodedImage, CodecError> {
    // A decoder that trips over a damaged file must not take the calling thread with it.
    panic::catch_unwind(|| decode_unguarded(bytes, format))
        .unwrap_or_else(|_| Err(CodecError::Corrupt("the decoder failed".into())))
}

fn decode_unguarded(bytes: &[u8], format: Format) -> Result<DecodedImage, CodecError> {
    let without_metadata = |pixels, icc: Option<Vec<u8>>| DecodedImage {
        pixels: match &icc {
            Some(icc) => convert_to_srgb(pixels, icc),
            None => pixels,
        },
        format,
        metadata: Metadata::default(),
    };
    match format {
        Format::Svg => return Ok(without_metadata(svg::decode(bytes)?, None)),
        Format::Psd => {
            let (pixels, icc) = psd::decode(bytes, check_size)?;
            return Ok(without_metadata(pixels, icc));
        }
        _ => {}
    }
    let Some(image_format) = format.to_image() else {
        let (pixels, icc) = decode_with_windows(bytes, format)?;
        return Ok(without_metadata(pixels, icc));
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;

    let (width, height) = decoder.dimensions();
    check_size(Size::new(width, height))?;

    // Broken metadata shouldn't keep the image itself from opening.
    let icc = decoder.icc_profile().ok().flatten();
    let exif = decoder.exif_metadata().ok().flatten();
    let orientation = decoder.orientation().ok();

    let image = DynamicImage::from_decoder(decoder)?;
    let size = Size::new(image.width(), image.height());
    let pixels = match image {
        DynamicImage::ImageRgb8(image) => PixelBuffer::from_rgb(size, image.as_raw())?,
        image => PixelBuffer::from_rgba(size, image.into_rgba8().into_raw())?,
    };
    let change = orientation.map_or_else(Reorientation::default, |orientation| {
        Reorientation::from_exif(orientation.to_exif().into())
    });
    let pixels = if change == Reorientation::default() {
        pixels
    } else {
        change.apply(&pixels)
    };
    let pixels = match &icc {
        Some(icc) => convert_to_srgb(pixels, icc),
        None => pixels,
    };
    Ok(DecodedImage {
        pixels,
        format,
        metadata: Metadata::from_exif(exif),
    })
}

type WindowsImage = (PixelBuffer, Option<Vec<u8>>);

#[cfg(windows)]
fn decode_with_windows(bytes: &[u8], format: Format) -> Result<WindowsImage, CodecError> {
    crate::wic::decode(bytes, format, check_size)
}

#[cfg(not(windows))]
fn decode_with_windows(_: &[u8], format: Format) -> Result<WindowsImage, CodecError> {
    Err(format
        .windows_extension()
        .map_or(CodecError::UnknownFormat, CodecError::ExtensionMissing))
}
