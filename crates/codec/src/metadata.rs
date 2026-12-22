use exif::{In, Tag};
use image::metadata::Orientation;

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

#[derive(Clone, Debug, Default)]
pub struct Metadata {
    /// Orientation is already removed, because decoded pixels are upright.
    pub(crate) exif: Option<Vec<u8>>,
}

impl Metadata {
    pub(crate) fn from_exif(exif: Option<Vec<u8>>) -> Self {
        Self {
            exif: exif.map(|mut exif| {
                let _ = Orientation::remove_from_exif_chunk(&mut exif);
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
