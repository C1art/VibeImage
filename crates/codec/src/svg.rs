use std::sync::LazyLock;

use pixels::{PixelBuffer, Size};
use resvg::{tiny_skia, usvg};

use crate::CodecError;

/// Small drawings, mostly icons, are drawn larger, or they would be blurry when zoomed in.
const MIN_LONG_SIDE: f32 = 1024.0;
const MAX_LONG_SIDE: f32 = 8192.0;
const SEARCHED_BYTES: usize = 4096;
/// Deeper nesting could exhaust a worker thread's stack.
const MAX_DEPTH: u32 = 200;

/// Listed when the first drawing with text needs them, because that is slow.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

pub(crate) fn detect(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(SEARCHED_BYTES)];
    let text = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    text.trim_ascii_start().starts_with(b"<") && contains(text, b"<svg")
}

pub(crate) fn decode(bytes: &[u8]) -> Result<PixelBuffer, CodecError> {
    let options = usvg::Options {
        max_depth: MAX_DEPTH,
        ..usvg::Options::default()
    };
    let mut resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..usvg::Resolvers::default()
    };
    // Drawings from the internet have no business reading other files.
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_data(bytes, &options, &resolvers)
        .map_err(|error| CodecError::Corrupt(error.to_string()))?;

    let natural = tree.size();
    let long_side = natural.width().max(natural.height());
    let scale = long_side.clamp(MIN_LONG_SIDE, MAX_LONG_SIDE) / long_side;
    let side = |length: f32| ((length * scale).round() as u32).max(1);
    let size = Size::new(side(natural.width()), side(natural.height()));
    let mut canvas = tiny_skia::Pixmap::new(size.width, size.height).ok_or(CodecError::TooLarge)?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Ok(PixelBuffer::from_rgba(size, canvas.take_demultiplied())?)
}

fn contains(text: &[u8], word: &[u8]) -> bool {
    text.windows(word.len()).any(|window| window == word)
}
