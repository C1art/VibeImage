//! Changes the orientation tag of a JPEG file without touching its image data.

use std::ops::Range;

use crate::CodecError;

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const ORIENTATION_TAG: u16 = 0x0112;
const SHORT_TYPE: u16 = 3;
const ENTRY_LENGTH: usize = 12;

#[derive(Clone, Copy)]
enum ByteOrder {
    Big,
    Little,
}

impl ByteOrder {
    fn read_u16(self, bytes: &[u8], at: usize) -> Option<u16> {
        let raw = bytes.get(at..)?.first_chunk()?;
        Some(match self {
            Self::Big => u16::from_be_bytes(*raw),
            Self::Little => u16::from_le_bytes(*raw),
        })
    }

    fn read_u32(self, bytes: &[u8], at: usize) -> Option<u32> {
        let raw = bytes.get(at..)?.first_chunk()?;
        Some(match self {
            Self::Big => u32::from_be_bytes(*raw),
            Self::Little => u32::from_le_bytes(*raw),
        })
    }

    fn u16(self, value: u16) -> [u8; 2] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }

    fn u32(self, value: u32) -> [u8; 4] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }
}

/// The first directory of a TIFF structure, which holds the orientation tag.
struct Directory {
    order: ByteOrder,
    offset: usize,
    entry_count: usize,
}

impl Directory {
    fn find(tiff: &[u8]) -> Option<Self> {
        let order = match tiff.get(..4)? {
            b"MM\0\x2a" => ByteOrder::Big,
            b"II\x2a\0" => ByteOrder::Little,
            _ => return None,
        };
        let offset = order.read_u32(tiff, 4)? as usize;
        let entry_count = usize::from(order.read_u16(tiff, offset)?);
        let directory = Self {
            order,
            offset,
            entry_count,
        };
        (directory.end() <= tiff.len()).then_some(directory)
    }

    fn entries(&self) -> Range<usize> {
        let start = self.offset + 2;
        start..start + self.entry_count * ENTRY_LENGTH
    }

    /// Includes the pointer to the next directory.
    fn end(&self) -> usize {
        self.entries().end + 4
    }

    /// Position of the orientation value.
    fn orientation_value(&self, tiff: &[u8]) -> Option<usize> {
        self.entries().step_by(ENTRY_LENGTH).find_map(|entry| {
            let is_orientation = self.order.read_u16(tiff, entry)? == ORIENTATION_TAG
                && self.order.read_u16(tiff, entry + 2)? == SHORT_TYPE;
            is_orientation.then_some(entry + 8)
        })
    }
}

pub(crate) fn orientation(jpeg: &[u8]) -> Option<u16> {
    let tiff = &jpeg[find_exif(jpeg)?];
    let directory = Directory::find(tiff)?;
    directory
        .order
        .read_u16(tiff, directory.orientation_value(tiff)?)
}

/// Unlinks the second directory, which describes the embedded preview.
pub(crate) fn remove_thumbnail(tiff: &mut [u8]) {
    if let Some(directory) = Directory::find(tiff) {
        tiff[directory.entries().end..directory.end()].fill(0);
    }
}

pub(crate) fn with_orientation(jpeg: &[u8], value: u16) -> Result<Vec<u8>, CodecError> {
    let Some(range) = find_exif(jpeg) else {
        return insert_exif(jpeg, value);
    };
    let tiff = &jpeg[range.clone()];
    let directory =
        Directory::find(tiff).ok_or_else(|| CodecError::Corrupt("unreadable EXIF data".into()))?;
    if let Some(position) = directory.orientation_value(tiff) {
        let mut output = jpeg.to_vec();
        let position = range.start + position;
        output[position..position + 2].copy_from_slice(&directory.order.u16(value));
        return Ok(output);
    }

    let tiff = add_orientation(tiff, &directory, value);
    let start = range.start - EXIF_HEADER.len() - 4;
    Ok([&jpeg[..start], &exif_segment(&tiff)?, &jpeg[range.end..]].concat())
}

/// Appends a copy of the directory with the extra tag, so that no other offset changes.
fn add_orientation(tiff: &[u8], directory: &Directory, value: u16) -> Vec<u8> {
    let order = directory.order;
    let mut output = tiff.to_vec();
    if !output.len().is_multiple_of(2) {
        output.push(0);
    }
    let offset = output.len() as u32;

    let mut entry = Vec::with_capacity(ENTRY_LENGTH);
    entry.extend(order.u16(ORIENTATION_TAG));
    entry.extend(order.u16(SHORT_TYPE));
    entry.extend(order.u32(1));
    entry.extend(order.u16(value));
    entry.extend([0, 0]);

    let existing = &tiff[directory.entries()];
    // Entries must stay sorted by tag.
    let split = existing
        .as_chunks::<ENTRY_LENGTH>()
        .0
        .iter()
        .take_while(|entry| {
            order
                .read_u16(&entry[..], 0)
                .is_some_and(|tag| tag < ORIENTATION_TAG)
        })
        .count()
        * ENTRY_LENGTH;
    output.extend(order.u16(directory.entry_count as u16 + 1));
    output.extend(&existing[..split]);
    output.extend(entry);
    output.extend(&existing[split..]);
    output.extend(&tiff[directory.entries().end..directory.end()]);
    output[4..8].copy_from_slice(&order.u32(offset));
    output
}

fn insert_exif(jpeg: &[u8], value: u16) -> Result<Vec<u8>, CodecError> {
    let [high, low] = value.to_be_bytes();
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    tiff.extend([high, low, 0, 0, 0, 0, 0, 0]);
    // JFIF requires its own segment to stay first.
    let position = segments(jpeg)
        .next()
        .filter(|segment| segment.marker == 0xe0)
        .map_or(2, |segment| segment.content.end);
    Ok([&jpeg[..position], &exif_segment(&tiff)?, &jpeg[position..]].concat())
}

fn exif_segment(tiff: &[u8]) -> Result<Vec<u8>, CodecError> {
    let length = u16::try_from(tiff.len() + EXIF_HEADER.len() + 2)
        .map_err(|_| CodecError::Unencodable("its EXIF data is full".into()))?;
    Ok([&[0xff, 0xe1], &length.to_be_bytes()[..], EXIF_HEADER, tiff].concat())
}

/// The TIFF structure inside the EXIF segment.
fn find_exif(jpeg: &[u8]) -> Option<Range<usize>> {
    segments(jpeg)
        .find(|segment| {
            segment.marker == 0xe1 && jpeg[segment.content.clone()].starts_with(EXIF_HEADER)
        })
        .map(|segment| segment.content.start + EXIF_HEADER.len()..segment.content.end)
}

struct Segment {
    marker: u8,
    content: Range<usize>,
}

/// The segments before the image data.
fn segments(jpeg: &[u8]) -> impl Iterator<Item = Segment> + '_ {
    const START_OF_SCAN: u8 = 0xda;
    let mut position = 2;
    std::iter::from_fn(move || {
        let &[0xff, marker, high, low] = jpeg.get(position..)?.first_chunk()? else {
            return None;
        };
        let end = position + 2 + usize::from(u16::from_be_bytes([high, low]));
        let start = position + 4;
        if marker == START_OF_SCAN || start > end || end > jpeg.len() {
            return None;
        }
        position = end;
        Some(Segment {
            marker,
            content: start..end,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_the_preview_keeps_the_main_directory() {
        // One entry each: the camera in the first directory, the compression in the second.
        let mut tiff = b"II\x2a\0\x08\0\0\0\x01\0\x10\x01\x02\0\x04\0\0\0Cam\0".to_vec();
        tiff.extend(26_u32.to_le_bytes());
        tiff.extend(b"\x01\0\x03\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
        let fields = |tiff: &[u8]| {
            let exif = exif::Reader::new().read_raw(tiff.to_vec()).unwrap();
            let tags: Vec<_> = exif.fields().map(|field| field.tag).collect();
            tags
        };
        assert_eq!(fields(&tiff), [exif::Tag::Model, exif::Tag::Compression]);
        remove_thumbnail(&mut tiff);
        assert_eq!(fields(&tiff), [exif::Tag::Model]);
    }
}
