use std::{fs::File, io::Cursor, io::Read, path::Path};

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use pixels::{PixelBuffer, Size};

use crate::{CodecError, Format, Metadata, color::convert_to_srgb};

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
    decode(&read_file(path)?)
}

/// Decodes a still image, or the first frame of an animation.
pub fn decode(bytes: &[u8]) -> Result<DecodedImage, CodecError> {
    let format = Format::detect(bytes).ok_or(CodecError::UnknownFormat)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format.to_image());
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;

    let (width, height) = decoder.dimensions();
    let decoded_bytes = Size::new(width, height)
        .rgba_len()
        .ok_or(CodecError::TooLarge)?;
    if decoded_bytes as u64 > MAX_DECODE_BYTES {
        return Err(CodecError::TooLarge);
    }

    // Broken metadata shouldn't keep the image itself from opening.
    let icc = decoder.icc_profile().ok().flatten();
    let exif = decoder.exif_metadata().ok().flatten();
    let orientation = decoder.orientation().ok();

    let mut image = DynamicImage::from_decoder(decoder)?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }

    let size = Size::new(image.width(), image.height());
    let pixels = PixelBuffer::from_rgba(size, image.into_rgba8().into_raw())?;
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
