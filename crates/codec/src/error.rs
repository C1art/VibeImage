use std::{fmt, io};

use pixels::BufferError;

#[derive(Debug)]
pub enum CodecError {
    Io(io::Error),
    /// The content isn't an image type we can read.
    UnknownFormat,
    /// Windows can open this format after installing the named Microsoft Store extension.
    ExtensionMissing(&'static str),
    /// The file or its pixels exceed what we are willing to load.
    TooLarge,
    Corrupt(String),
    /// The target format can't hold this image.
    Unencodable(String),
    /// A file that was just written didn't read back as the same image.
    VerificationFailed,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::UnknownFormat => f.write_str("this file type isn't supported"),
            Self::ExtensionMissing(name) => write!(
                f,
                "Windows needs the free \"{name}\" from the Microsoft Store for this file type"
            ),
            Self::TooLarge => f.write_str("the image is too large to open"),
            Self::Corrupt(reason) => write!(f, "the image is damaged or incomplete ({reason})"),
            Self::Unencodable(reason) => write!(f, "the image can't be saved ({reason})"),
            Self::VerificationFailed => {
                f.write_str("the saved file couldn't be verified, so the original was kept")
            }
        }
    }
}

impl std::error::Error for CodecError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for CodecError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<BufferError> for CodecError {
    fn from(error: BufferError) -> Self {
        match error {
            BufferError::TooLarge(_) => Self::TooLarge,
            BufferError::LengthMismatch { .. } => Self::Corrupt(error.to_string()),
        }
    }
}

impl From<image::ImageError> for CodecError {
    fn from(error: image::ImageError) -> Self {
        match error {
            image::ImageError::IoError(error) if error.kind() != io::ErrorKind::UnexpectedEof => {
                Self::Io(error)
            }
            image::ImageError::Limits(_) => Self::TooLarge,
            image::ImageError::Unsupported(_) => Self::UnknownFormat,
            other => Self::Corrupt(other.to_string()),
        }
    }
}
