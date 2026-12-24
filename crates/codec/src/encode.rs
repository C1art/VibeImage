use std::io::Cursor;

use image::{
    ExtendedColorType, ImageEncoder,
    codecs::{
        bmp::BmpEncoder, gif::GifEncoder, ico::IcoEncoder, jpeg::JpegEncoder, png::PngEncoder,
        tiff::TiffEncoder, webp::WebPEncoder,
    },
};
use pixels::{PixelBuffer, Rgba8, Size};
use rayon::prelude::*;

use crate::{CodecError, Format, Metadata};

#[derive(Clone, Copy, Debug)]
pub struct EncodeOptions {
    pub format: Format,
    /// 1 to 100; only JPEG uses it.
    pub quality: u8,
    /// Shows through transparent areas in formats without transparency.
    pub background: Rgba8,
}

impl EncodeOptions {
    pub const fn new(format: Format) -> Self {
        Self {
            format,
            quality: 92,
            background: Rgba8([255; 4]),
        }
    }
}

/// Encodes sRGB pixels, keeping `metadata` where the format supports it.
pub fn encode(
    image: &PixelBuffer,
    metadata: &Metadata,
    options: EncodeOptions,
) -> Result<Vec<u8>, CodecError> {
    let mut output = Cursor::new(Vec::new());
    match options.format {
        Format::Png => write(PngEncoder::new(&mut output), image, metadata)?,
        Format::WebP => write(WebPEncoder::new_lossless(&mut output), image, metadata)?,
        Format::Tiff => write(TiffEncoder::new(&mut output), image, metadata)?,
        Format::Bmp => write(BmpEncoder::new(&mut output), image, metadata)?,
        Format::Ico => {
            if image.size().width > 256 || image.size().height > 256 {
                return Err(CodecError::Unencodable(
                    "ICO images can be at most 256x256 pixels".into(),
                ));
            }
            write(IcoEncoder::new(&mut output), image, metadata)?;
        }
        Format::Gif => {
            let size = image.size();
            GifEncoder::new(&mut output)
                .encode(
                    image.as_bytes(),
                    size.width,
                    size.height,
                    ExtendedColorType::Rgba8,
                )
                .map_err(unencodable)?;
        }
        Format::Heic | Format::Avif | Format::Raw | Format::Svg | Format::Psd => {
            return Err(CodecError::Unencodable(format!(
                "writing {} files isn't supported",
                options.format.name()
            )));
        }
        Format::Jpeg => {
            let mut encoder =
                JpegEncoder::new_with_quality(&mut output, options.quality.clamp(1, 100));
            attach(&mut encoder, metadata);
            let size = image.size();
            encoder
                .write_image(
                    &flattened(image, options.background),
                    size.width,
                    size.height,
                    ExtendedColorType::Rgb8,
                )
                .map_err(unencodable)?;
        }
    }
    Ok(output.into_inner())
}

fn write(
    mut encoder: impl ImageEncoder,
    image: &PixelBuffer,
    metadata: &Metadata,
) -> Result<(), CodecError> {
    attach(&mut encoder, metadata);
    let Size { width, height } = image.size();
    if image.is_opaque() {
        // Files are smaller without the transparency that nothing has.
        let colors = colors(image, |&[r, g, b, _]| [r, g, b]);
        encoder.write_image(&colors, width, height, ExtendedColorType::Rgb8)
    } else {
        encoder.write_image(image.as_bytes(), width, height, ExtendedColorType::Rgba8)
    }
    .map_err(unencodable)
}

fn colors(image: &PixelBuffer, color: impl Fn(&[u8; 4]) -> [u8; 3] + Sync) -> Vec<u8> {
    let mut colors = vec![0; image.pixels().len() * 3];
    let targets = colors.as_chunks_mut::<3>().0.par_iter_mut();
    targets
        .zip(image.pixels())
        .for_each(|(target, pixel)| *target = color(pixel));
    colors
}

fn attach(encoder: &mut impl ImageEncoder, metadata: &Metadata) {
    if let Some(exif) = &metadata.exif {
        // Formats without EXIF support refuse it; the caller warns about that before saving.
        let _ = encoder.set_exif_metadata(exif.clone());
    }
}

fn unencodable(error: image::ImageError) -> CodecError {
    CodecError::Unencodable(error.to_string())
}

fn flattened(image: &PixelBuffer, background: Rgba8) -> Vec<u8> {
    let Rgba8([r, g, b, _]) = background;
    colors(image, |&[pr, pg, pb, alpha]| {
        let mix = |top: u8, bottom: u8| {
            let alpha = u32::from(alpha);
            ((u32::from(top) * alpha + u32::from(bottom) * (255 - alpha) + 127) / 255) as u8
        };
        [mix(pr, r), mix(pg, g), mix(pb, b)]
    })
}
