use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use pixels::PixelBuffer;
use rayon::prelude::*;

const BYTES_PER_JOB: usize = 256 * 1024;

/// Converts pixels from the embedded profile to sRGB.
///
/// Unusable profiles leave the pixels as they are: slightly wrong colors beat no image.
pub(crate) fn convert_to_srgb(image: PixelBuffer, icc: &[u8]) -> PixelBuffer {
    let Ok(profile) = ColorProfile::new_from_slice(icc) else {
        return image;
    };
    // Gray and CMYK sources are already RGB by now, so their profiles no longer describe them.
    if profile.color_space != DataColorSpace::Rgb {
        return image;
    }
    let Ok(transform) = profile.create_transform_8bit(
        Layout::Rgba,
        &ColorProfile::new_srgb(),
        Layout::Rgba,
        TransformOptions::default(),
    ) else {
        return image;
    };

    let mut converted = vec![0; image.as_bytes().len()];
    let result = converted
        .par_chunks_mut(BYTES_PER_JOB)
        .zip(image.as_bytes().par_chunks(BYTES_PER_JOB))
        .try_for_each(|(target, source)| transform.transform(source, target));
    match result {
        Ok(()) => PixelBuffer::from_rgba(image.size(), converted).unwrap_or(image),
        Err(_) => image,
    }
}
