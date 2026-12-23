use std::path::Path;

use image::{ColorType, ImageDecoder, ImageReader};
use pixels::{PixelBuffer, QuarterTurn};

use crate::{
    CodecError, EncodeOptions, Format, decode, decode_as, encode, is_animated, jpeg_exif,
    read_file, save_file,
};

/// A change of orientation: mirrored left to right first, then turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reorientation {
    pub mirrored: bool,
    pub turn: QuarterTurn,
}

impl Reorientation {
    pub fn apply(self, image: &PixelBuffer) -> PixelBuffer {
        if self.mirrored {
            image.flipped_horizontally().rotated(self.turn)
        } else {
            image.rotated(self.turn)
        }
    }

    /// The single change equal to doing `self` and then `next`.
    pub(crate) fn then(self, next: Self) -> Self {
        // Mirroring after a turn is the same as mirroring first and turning the other way.
        let first = quarters(self.turn);
        let first = if next.mirrored { 4 - first } else { first };
        Self {
            mirrored: self.mirrored != next.mirrored,
            turn: turn(first + quarters(next.turn)),
        }
    }

    pub(crate) fn from_exif(value: u16) -> Self {
        let (mirrored, quarters) = match value {
            2 => (true, 0),
            3 => (false, 2),
            4 => (true, 2),
            5 => (true, 3),
            6 => (false, 1),
            7 => (true, 1),
            8 => (false, 3),
            _ => (false, 0),
        };
        Self {
            mirrored,
            turn: turn(quarters),
        }
    }

    pub(crate) fn to_exif(self) -> u16 {
        match (self.mirrored, quarters(self.turn)) {
            (false, 0) => 1,
            (true, 0) => 2,
            (false, 2) => 3,
            (true, 2) => 4,
            (true, 3) => 5,
            (false, 1) => 6,
            (true, _) => 7,
            (false, _) => 8,
        }
    }
}

fn quarters(turn: QuarterTurn) -> u8 {
    match turn {
        QuarterTurn::None => 0,
        QuarterTurn::Quarter => 1,
        QuarterTurn::Half => 2,
        QuarterTurn::ThreeQuarters => 3,
    }
}

fn turn(quarters: u8) -> QuarterTurn {
    match quarters % 4 {
        0 => QuarterTurn::None,
        1 => QuarterTurn::Quarter,
        2 => QuarterTurn::Half,
        _ => QuarterTurn::ThreeQuarters,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossPolicy {
    /// Stop and report what would be lost.
    Refuse,
    Accept,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReorientOutcome {
    Saved,
    /// Nothing was written, because these properties of the file would be lost.
    WouldLose(Vec<&'static str>),
}

/// Rewrites an image file with a new orientation.
///
/// JPEG files keep their exact pixel data; only their orientation tag changes.
pub fn reorient_file(
    path: &Path,
    change: Reorientation,
    policy: LossPolicy,
) -> Result<ReorientOutcome, CodecError> {
    let original = read_file(path)?;
    let format = Format::identify(&original, path).ok_or(CodecError::UnknownFormat)?;
    if is_animated(&original) {
        return Err(CodecError::Unencodable(
            "rotating animations isn't supported".into(),
        ));
    }
    let decoded = decode_as(&original, format)?;
    let expected = change.apply(&decoded.pixels);

    let bytes = if format == Format::Jpeg {
        let current = Reorientation::from_exif(jpeg_exif::orientation(&original).unwrap_or(1));
        jpeg_exif::with_orientation(&original, current.then(change).to_exif())?
    } else {
        let losses = rewrite_losses(&original, format)?;
        if policy == LossPolicy::Refuse && !losses.is_empty() {
            return Ok(ReorientOutcome::WouldLose(losses));
        }
        encode(&expected, &decoded.metadata, EncodeOptions::new(format))?
    };
    save_file(path, &bytes, |written| {
        decode(written).is_ok_and(|image| image.pixels == expected)
    })?;
    Ok(ReorientOutcome::Saved)
}

fn rewrite_losses(bytes: &[u8], format: Format) -> Result<Vec<&'static str>, CodecError> {
    let Some(image_format) = format.to_image() else {
        // Encoding explains that these can't be written.
        return Ok(Vec::new());
    };
    let mut decoder =
        ImageReader::with_format(std::io::Cursor::new(bytes), image_format).into_decoder()?;
    let mut losses = Vec::new();
    if !matches!(
        decoder.color_type(),
        ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8
    ) {
        losses.push("color depth above 8 bits");
    }
    if decoder.icc_profile().ok().flatten().is_some() {
        losses.push("the embedded color profile (colors are converted to sRGB)");
    }
    if format == Format::Tiff {
        losses.push("extra pages and metadata");
    }
    if format == Format::Ico {
        losses.push("other icon sizes");
    }
    Ok(losses)
}
