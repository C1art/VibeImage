use std::path::Path;

use image::ImageFormat;

use crate::{psd, svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    Tiff,
    Ico,
    Heic,
    Avif,
    Svg,
    Psd,
    /// Any camera RAW format.
    Raw,
}

impl Format {
    pub const ALL: [Self; 12] = [
        Self::Png,
        Self::Jpeg,
        Self::Gif,
        Self::WebP,
        Self::Bmp,
        Self::Tiff,
        Self::Ico,
        Self::Heic,
        Self::Avif,
        Self::Svg,
        Self::Psd,
        Self::Raw,
    ];

    /// Detects the format from the file's first bytes; the file name may be wrong.
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        if let Some(format) = detect_heif(bytes) {
            return Some(format);
        }
        if psd::detect(bytes) {
            return Some(Self::Psd);
        }
        if svg::detect(bytes) {
            return Some(Self::Svg);
        }
        let detected = image::guess_format(bytes).ok()?;
        Self::ALL
            .into_iter()
            .find(|format| format.to_image() == Some(detected))
    }

    /// Like [`detect`](Self::detect), but also recognizes camera RAW files, most of which look
    /// like TIFF files holding just a thumbnail.
    pub fn identify(bytes: &[u8], path: &Path) -> Option<Self> {
        match Self::from_path(path) {
            Some(Self::Raw) => Some(Self::Raw),
            _ => Self::detect(bytes),
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|format| format.extensions().contains(&extension.as_str()))
    }

    /// Lowercase, preferred extension first.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Self::Gif => &["gif"],
            Self::WebP => &["webp"],
            Self::Bmp => &["bmp", "dib"],
            Self::Tiff => &["tif", "tiff"],
            Self::Ico => &["ico"],
            Self::Heic => &["heic", "heif", "hif"],
            Self::Avif => &["avif"],
            Self::Svg => &["svg"],
            Self::Psd => &["psd", "psb"],
            Self::Raw => &[
                "dng", "cr2", "cr3", "nef", "nrw", "arw", "sr2", "raf", "orf", "rw2", "pef", "srw",
            ],
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Ico => "ICO",
            Self::Heic => "HEIC",
            Self::Avif => "AVIF",
            Self::Svg => "SVG",
            Self::Psd => "Photoshop",
            Self::Raw => "Camera RAW",
        }
    }

    /// The Microsoft Store extension that adds this format to Windows.
    pub(crate) const fn windows_extension(self) -> Option<&'static str> {
        match self {
            Self::Heic => Some("HEIF Image Extensions"),
            Self::Avif => Some("AV1 Video Extension"),
            Self::Raw => Some("Raw Image Extension"),
            _ => None,
        }
    }

    /// `None` for formats that the `image` crate can't decode.
    pub(crate) const fn to_image(self) -> Option<ImageFormat> {
        Some(match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Gif => ImageFormat::Gif,
            Self::WebP => ImageFormat::WebP,
            Self::Bmp => ImageFormat::Bmp,
            Self::Tiff => ImageFormat::Tiff,
            Self::Ico => ImageFormat::Ico,
            Self::Heic | Self::Avif | Self::Svg | Self::Psd | Self::Raw => return None,
        })
    }
}

/// HEIC and AVIF share a container and differ only in the brands it lists.
fn detect_heif(bytes: &[u8]) -> Option<Format> {
    let length = u32::from_be_bytes(*bytes.first_chunk()?) as usize;
    if bytes.get(4..8)? != b"ftyp" {
        return None;
    }
    let brands = bytes.get(8..length.min(bytes.len()))?.as_chunks::<4>().0;
    brands.iter().find_map(|brand| match brand {
        b"avif" | b"avis" => Some(Format::Avif),
        b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" => Some(Format::Heic),
        _ => None,
    })
}
