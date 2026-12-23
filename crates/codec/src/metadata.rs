use exif::{In, Tag};
use image::metadata::Orientation;

use crate::jpeg_exif;

/// Tags worth showing, in display order.
const SHOWN_TAGS: [(Tag, &str); 12] = [
    (Tag::DateTimeOriginal, "Taken"),
    (Tag::Make, "Camera maker"),
    (Tag::Model, "Camera"),
    (Tag::LensModel, "Lens"),
    (Tag::ExposureTime, "Exposure"),
    (Tag::FNumber, "Aperture"),
    (Tag::PhotographicSensitivity, "ISO"),
    (Tag::FocalLength, "Focal length"),
    (Tag::Flash, "Flash"),
    (Tag::Software, "Software"),
    (Tag::Artist, "Artist"),
    (Tag::Copyright, "Copyright"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataEntry {
    pub label: &'static str,
    pub value: String,
}

impl MetadataEntry {
    /// Every label that can occur, so that they can be translated.
    pub fn labels() -> impl Iterator<Item = &'static str> {
        SHOWN_TAGS.iter().map(|(_, label)| *label)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Metadata {
    /// Without orientation, because decoded pixels are upright, and without the preview image,
    /// which would show the original instead of the edited picture.
    pub(crate) exif: Option<Vec<u8>>,
}

impl Metadata {
    pub(crate) fn from_exif(exif: Option<Vec<u8>>) -> Self {
        Self {
            exif: exif.map(|mut exif| {
                let _ = Orientation::remove_from_exif_chunk(&mut exif);
                jpeg_exif::remove_thumbnail(&mut exif);
                exif
            }),
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.exif.is_none()
    }

    /// Human-readable camera details; empty if there are none or they are unreadable.
    pub fn entries(&self) -> Vec<MetadataEntry> {
        let Some(exif) = self
            .exif
            .clone()
            .and_then(|bytes| exif::Reader::new().read_raw(bytes).ok())
        else {
            return Vec::new();
        };
        SHOWN_TAGS
            .iter()
            .filter_map(|&(tag, label)| {
                let field = exif.get_field(tag, In::PRIMARY)?;
                let value = field.display_value().with_unit(&exif).to_string();
                let value = value.trim_matches(['"', ' ']).to_owned();
                (!value.is_empty()).then_some(MetadataEntry { label, value })
            })
            .collect()
    }
}
