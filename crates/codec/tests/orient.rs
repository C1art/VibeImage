use std::{fs, path::PathBuf};

use codec::{
    EncodeOptions, Format, LossPolicy, Metadata, ReorientOutcome, Reorientation, decode, encode,
    reorient_file,
};
use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder};
use pixels::{PixelBuffer, QuarterTurn, Size};

const TURNS: [QuarterTurn; 4] = [
    QuarterTurn::None,
    QuarterTurn::Quarter,
    QuarterTurn::Half,
    QuarterTurn::ThreeQuarters,
];

fn changes() -> impl Iterator<Item = Reorientation> {
    [false, true]
        .into_iter()
        .flat_map(|mirrored| TURNS.map(|turn| Reorientation { mirrored, turn }))
}

fn sample() -> PixelBuffer {
    let data = (0..24_u8 * 10)
        .flat_map(|i| [i, 255 - i, i / 2, 255])
        .collect();
    PixelBuffer::from_rgba(Size::new(24, 10), data).unwrap()
}

/// EXIF with a camera model, and optionally an orientation.
fn exif(orientation: Option<u8>) -> Vec<u8> {
    let count = 1 + u8::from(orientation.is_some());
    let mut exif = vec![b'I', b'I', 0x2a, 0, 8, 0, 0, 0, count, 0];
    exif.extend([0x10, 0x01, 2, 0, 4, 0, 0, 0, b'C', b'a', b'm', 0]);
    if let Some(value) = orientation {
        exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, value, 0, 0, 0]);
    }
    exif.extend([0; 4]);
    exif
}

fn jpeg(exif: Option<Vec<u8>>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 90);
    if let Some(exif) = exif {
        encoder.set_exif_metadata(exif).unwrap();
    }
    let rgb: Vec<u8> = sample()
        .pixels()
        .iter()
        .flat_map(|&[r, g, b, _]| [r, g, b])
        .collect();
    encoder
        .write_image(&rgb, 24, 10, ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("vibeimage-{}-{name}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn jpegs_are_reoriented_without_recompression_from_any_starting_orientation() {
    let starts = (1..=8).map(|value| Some(exif(Some(value))));
    for (index, start) in starts.chain([Some(exif(None)), None]).enumerate() {
        let had_exif = start.is_some();
        let original = jpeg(start);
        let before = decode(&original).unwrap();
        for change in changes() {
            let file = TempFile::new("lossless.jpg", &original);
            let outcome = reorient_file(&file.0, change, LossPolicy::Refuse).unwrap();
            assert_eq!(outcome, ReorientOutcome::Saved);

            let saved = fs::read(&file.0).unwrap();
            let after = decode(&saved).unwrap();
            assert_eq!(
                after.pixels,
                change.apply(&before.pixels),
                "{index} {change:?}"
            );
            if had_exif {
                assert_eq!(after.metadata.entries(), before.metadata.entries());
                assert_eq!(after.metadata.entries()[0].value, "Cam");
            }
            let tail = original.len() - 300;
            assert!(saved.ends_with(&original[tail..]), "image data changed");
        }
    }
}

#[test]
fn lossless_formats_are_rewritten() {
    let options = EncodeOptions::new(Format::Png);
    let png = encode(&sample(), &Metadata::default(), options).unwrap();
    let change = Reorientation {
        mirrored: true,
        turn: QuarterTurn::Quarter,
    };
    let file = TempFile::new("rewrite.png", &png);
    reorient_file(&file.0, change, LossPolicy::Refuse).unwrap();
    let saved = decode(&fs::read(&file.0).unwrap()).unwrap();
    assert_eq!(saved.pixels, change.apply(&sample()));
}

#[test]
fn losing_color_depth_needs_consent() {
    let mut deep = Vec::new();
    PngEncoder::new(&mut deep)
        .write_image(&[1, 2, 3, 4, 5, 6], 1, 1, ExtendedColorType::Rgb16)
        .unwrap();
    let file = TempFile::new("deep.png", &deep);
    let change = Reorientation {
        mirrored: false,
        turn: QuarterTurn::Half,
    };
    let outcome = reorient_file(&file.0, change, LossPolicy::Refuse).unwrap();
    assert!(matches!(outcome, ReorientOutcome::WouldLose(losses) if losses.len() == 1));
    assert_eq!(fs::read(&file.0).unwrap(), deep);
    let outcome = reorient_file(&file.0, change, LossPolicy::Accept).unwrap();
    assert_eq!(outcome, ReorientOutcome::Saved);
}
