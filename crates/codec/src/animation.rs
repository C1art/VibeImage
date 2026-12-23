use std::{io::Cursor, ops::ControlFlow, time::Duration};

use image::{
    AnimationDecoder, Frames, ImageDecoder,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
};
use pixels::{PixelBuffer, Size};

use crate::{CodecError, Format, color::convert_to_srgb, decode::limits};

/// Browsers show faster frames at this delay too; many old GIFs rely on it.
const DEFAULT_DELAY: Duration = Duration::from_millis(100);
const SHORTEST_DELAY: Duration = Duration::from_millis(20);

#[derive(Debug)]
pub struct Frame {
    pub pixels: PixelBuffer,
    pub delay: Duration,
}

/// Decodes an animation frame by frame until `on_frame` breaks.
///
/// Still images produce no frames.
pub fn decode_animation(
    bytes: &[u8],
    mut on_frame: impl FnMut(Frame) -> ControlFlow<()>,
) -> Result<(), CodecError> {
    let input = Cursor::new(bytes);
    let (frames, icc): (Frames<'_>, _) = match Format::detect(bytes) {
        Some(Format::Gif) => {
            let mut decoder = GifDecoder::new(input)?;
            decoder.set_limits(limits())?;
            (decoder.into_frames(), None)
        }
        Some(Format::WebP) => {
            let mut decoder = WebPDecoder::new(input)?;
            if !decoder.has_animation() {
                return Ok(());
            }
            decoder.set_limits(limits())?;
            let icc = decoder.icc_profile().ok().flatten();
            (decoder.into_frames(), icc)
        }
        Some(Format::Png) => {
            let mut decoder = PngDecoder::with_limits(input, limits())?;
            if !decoder.is_apng()? {
                return Ok(());
            }
            let icc = decoder.icc_profile().ok().flatten();
            (decoder.apng()?.into_frames(), icc)
        }
        _ => return Ok(()),
    };

    for frame in frames {
        let frame = frame?;
        let delay = match Duration::from(frame.delay()) {
            delay if delay < SHORTEST_DELAY => DEFAULT_DELAY,
            delay => delay,
        };
        let buffer = frame.into_buffer();
        let size = Size::new(buffer.width(), buffer.height());
        let mut pixels = PixelBuffer::from_rgba(size, buffer.into_raw())?;
        if let Some(icc) = &icc {
            pixels = convert_to_srgb(pixels, icc);
        }
        if on_frame(Frame { pixels, delay }).is_break() {
            break;
        }
    }
    Ok(())
}

/// Whether the file claims to have more than one frame; cheap, decodes no pixels.
pub fn is_animated(bytes: &[u8]) -> bool {
    let input = Cursor::new(bytes);
    match Format::detect(bytes) {
        // GIF has no frame count, so any GIF may be animated.
        Some(Format::Gif) => true,
        Some(Format::WebP) => WebPDecoder::new(input).is_ok_and(|decoder| decoder.has_animation()),
        Some(Format::Png) => PngDecoder::with_limits(input, limits())
            .and_then(|decoder| decoder.is_apng())
            .unwrap_or(false),
        _ => false,
    }
}
