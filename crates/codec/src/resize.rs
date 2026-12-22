use std::path::Path;

use fast_image_resize::{PixelType, Resizer, images::Image, images::ImageRef};
use pixels::{PixelBuffer, Size};

use crate::{CodecError, decode_file};

/// Scales an image down so that both sides are at most `max_side`. Never enlarges it.
pub fn shrink(image: PixelBuffer, max_side: u32) -> Result<PixelBuffer, CodecError> {
    let size = image.size();
    let long_side = size.width.max(size.height);
    if long_side <= max_side || max_side == 0 {
        return Ok(image);
    }
    let scale = f64::from(max_side) / f64::from(long_side);
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    let target = Size::new(side(size.width), side(size.height));

    let failed = |error: &dyn std::fmt::Display| CodecError::Corrupt(error.to_string());
    let source = ImageRef::new(size.width, size.height, image.as_bytes(), PixelType::U8x4)
        .map_err(|error| failed(&error))?;
    let mut result = Image::new(target.width, target.height, PixelType::U8x4);
    // Takes care of the straight alpha on its own.
    Resizer::new()
        .resize(&source, &mut result, None)
        .map_err(|error| failed(&error))?;
    Ok(PixelBuffer::from_rgba(target, result.into_vec())?)
}

pub fn thumbnail(path: &Path, max_side: u32) -> Result<PixelBuffer, CodecError> {
    shrink(decode_file(path)?.pixels, max_side)
}
