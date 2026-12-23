use std::{fs, ops::ControlFlow, time::Duration};

use codec::{
    CodecError, EncodeOptions, Format, Metadata, decode, decode_animation, encode, save_file,
    shrink,
};
use image::{Delay, ImageEncoder, codecs::gif::GifEncoder, codecs::png::PngEncoder};
use pixels::{PixelBuffer, Rgba8, Size};

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR_BLUE: [u8; 4] = [0, 0, 255, 0];

/// Red on the left half, fully transparent blue on the right.
fn sample() -> PixelBuffer {
    let data = (0..16 * 8)
        .flat_map(|i| if i % 16 < 8 { RED } else { CLEAR_BLUE })
        .collect();
    PixelBuffer::from_rgba(Size::new(16, 8), data).unwrap()
}

/// Minimal big-endian EXIF block with a single orientation tag.
fn exif_with_orientation(value: u8) -> Vec<u8> {
    let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.extend([value, 0, 0, 0, 0, 0, 0]);
    exif
}

fn png_with(configure: impl FnOnce(&mut PngEncoder<&mut Vec<u8>>)) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    configure(&mut encoder);
    encoder
        .write_image(sample().as_bytes(), 16, 8, image::ExtendedColorType::Rgba8)
        .unwrap();
    bytes
}

#[test]
fn lossless_formats_round_trip_with_transparency() {
    for format in [
        Format::Png,
        Format::WebP,
        Format::Tiff,
        Format::Bmp,
        Format::Ico,
    ] {
        let bytes = encode(&sample(), &Metadata::default(), EncodeOptions::new(format)).unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.format, format);
        assert_eq!(decoded.pixels, sample(), "{format:?}");
    }
}

#[test]
fn jpeg_shows_the_background_through_transparency() {
    let options = EncodeOptions {
        background: Rgba8([0, 255, 0, 255]),
        ..EncodeOptions::new(Format::Jpeg)
    };
    let decoded = decode(&encode(&sample(), &Metadata::default(), options).unwrap()).unwrap();
    let Rgba8([r, g, b, a]) = decoded.pixels.get(15, 4).unwrap();
    assert!(r < 20 && g > 235 && b < 20 && a == 255, "{r} {g} {b} {a}");
}

#[test]
fn exif_orientation_is_applied_once() {
    let bytes = png_with(|encoder| encoder.set_exif_metadata(exif_with_orientation(6)).unwrap());
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.pixels.size(), Size::new(8, 16));
    assert_eq!(decoded.pixels.get(0, 0), Some(Rgba8(RED)));

    // Saving the upright pixels with the kept metadata must not turn them again.
    let options = EncodeOptions::new(Format::Png);
    let again = decode(&encode(&decoded.pixels, &decoded.metadata, options).unwrap()).unwrap();
    assert!(!again.metadata.is_empty());
    assert_eq!(again.pixels, decoded.pixels);
}

#[test]
fn embedded_profile_is_converted_to_srgb() {
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let bytes = png_with(|encoder| encoder.set_icc_profile(profile).unwrap());
    let pixels = PixelBuffer::filled(Size::new(1, 1), Rgba8([200, 100, 50, 77])).unwrap();
    let mut p3 = Vec::new();
    let mut encoder = PngEncoder::new(&mut p3);
    encoder
        .set_icc_profile(moxcms::ColorProfile::new_display_p3().encode().unwrap())
        .unwrap();
    encoder
        .write_image(pixels.as_bytes(), 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();

    // P3 (200, 100, 50) is a more saturated color in sRGB terms: more red, less green and blue.
    let Rgba8([r, g, b, a]) = decode(&p3).unwrap().pixels.get(0, 0).unwrap();
    assert!(r > 205 && g < 100 && b < 45 && a == 77, "{r} {g} {b} {a}");
    assert_eq!(decode(&bytes).unwrap().pixels.get(0, 0), Some(Rgba8(RED)));
}

#[test]
fn animations_yield_every_frame_with_sane_delays() {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        for delay in [0, 250] {
            let buffer = image::RgbaImage::from_raw(16, 8, sample().into_bytes()).unwrap();
            let delay = Delay::from_numer_denom_ms(delay, 1);
            encoder
                .encode_frame(image::Frame::from_parts(buffer, 0, 0, delay))
                .unwrap();
        }
    }
    let mut delays = Vec::new();
    decode_animation(&bytes, |frame| {
        delays.push(frame.delay);
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(delays, [100, 250].map(Duration::from_millis));
}

#[test]
fn damaged_files_are_errors() {
    let valid = png_with(|_| {});
    for length in 0..valid.len() - 12 {
        assert!(decode(&valid[..length]).is_err(), "cut at {length}");
    }
    assert!(matches!(
        decode(b"not an image"),
        Err(CodecError::UnknownFormat)
    ));
}

#[test]
fn huge_claimed_dimensions_are_refused() {
    let mut bmp = encode(
        &sample(),
        &Metadata::default(),
        EncodeOptions::new(Format::Bmp),
    )
    .unwrap();
    bmp[18..22].copy_from_slice(&60_000_i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&60_000_i32.to_le_bytes());
    assert!(matches!(decode(&bmp), Err(CodecError::TooLarge)));
}

#[test]
fn failed_verification_keeps_the_original() {
    let folder = std::env::temp_dir().join(format!("vibeimage-save-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("image.png");
    fs::write(&path, b"original").unwrap();

    assert!(save_file(&path, b"broken", |_| false).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    save_file(&path, b"new", |bytes| bytes == b"new").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn svg_is_drawn_sharply_and_never_reads_other_files() {
    let secret = std::env::temp_dir().join(format!("vibeimage-svg-{}.png", std::process::id()));
    fs::write(&secret, png_with(|_| {})).unwrap();
    let svg = format!(
        r##"<?xml version="1.0"?>
        <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
            width="16" height="8">
            <rect width="8" height="8" fill="#0f0"/>
            <image x="8" width="8" height="8" xlink:href="{}"/>
        </svg>"##,
        secret.display()
    );
    let decoded = decode(svg.as_bytes()).unwrap();
    fs::remove_file(&secret).unwrap();
    assert_eq!(decoded.format, Format::Svg);
    assert_eq!(decoded.pixels.size(), Size::new(1024, 512));
    assert_eq!(decoded.pixels.get(511, 300), Some(Rgba8([0, 255, 0, 255])));
    assert_eq!(decoded.pixels.get(600, 300), Some(Rgba8([0; 4])));
}

#[test]
fn hostile_svg_files_are_errors_or_images_but_never_crash() {
    let nested = |depth: usize| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">{}<rect width="9" height="9"/>{}</svg>"#,
            r#"<g opacity="0.99">"#.repeat(depth),
            "</g>".repeat(depth)
        )
    };
    assert!(decode(nested(60).as_bytes()).is_ok());
    let _ = decode(nested(190).as_bytes());
    let _ = decode(nested(100_000).as_bytes());
    let endless = r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">
        <g id="a"><use href="#a"/></g></svg>"##;
    let _ = decode(endless.as_bytes());
    let huge = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1e30" height="1"/>"#;
    if let Ok(decoded) = decode(huge.as_bytes()) {
        assert!(decoded.pixels.size().width <= 8192);
    }
}

#[test]
fn shrinking_ignores_the_color_of_transparent_pixels() {
    let small = shrink(sample(), 4).unwrap();
    assert_eq!(small.size(), Size::new(4, 2));
    for pixel in small.pixels().iter().filter(|pixel| pixel[3] > 0) {
        assert!(pixel[0] > 250 && pixel[2] < 5, "{pixel:?}");
    }
    assert_eq!(shrink(sample(), 16).unwrap(), sample());
}
