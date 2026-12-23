//! Decodes and encodes image files, including metadata.

mod animation;
mod color;
mod decode;
mod encode;
mod error;
mod format;
mod jpeg_exif;
mod metadata;
mod orient;
mod psd;
mod resize;
mod save;
mod svg;
#[cfg(windows)]
mod wic;

pub use animation::{Frame, decode_animation, is_animated};
pub use decode::{DecodedImage, decode, decode_as, decode_file, read_file};
pub use encode::{EncodeOptions, encode};
pub use error::CodecError;
pub use format::Format;
pub use metadata::{Metadata, MetadataEntry};
pub use orient::{LossPolicy, ReorientOutcome, Reorientation, reorient_file};
pub use resize::{shrink, thumbnail};
pub use save::save_file;
