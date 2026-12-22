//! Decodes and encodes image files, including metadata.

mod animation;
mod color;
mod decode;
mod encode;
mod error;
mod format;
mod metadata;
mod save;

pub use animation::{Frame, decode_animation};
pub use decode::{DecodedImage, decode, decode_file, read_file};
pub use encode::{EncodeOptions, encode};
pub use error::CodecError;
pub use format::Format;
pub use metadata::{Metadata, MetadataEntry};
pub use save::save_file;
