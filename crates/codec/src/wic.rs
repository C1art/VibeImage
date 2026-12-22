//! Formats that Windows decodes itself, using codecs from the Microsoft Store.

use std::ptr;

use pixels::{PixelBuffer, Size};
use windows::Win32::{
    Foundation::{
        WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND,
        WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
    },
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode,
        IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
};

use crate::{CodecError, Format};

/// Decodes the first image and returns it with its color profile, if it has one.
pub(crate) fn decode(
    bytes: &[u8],
    format: Format,
    check_size: impl FnOnce(Size) -> Result<(), CodecError>,
) -> Result<(PixelBuffer, Option<Vec<u8>>), CodecError> {
    let to_error = |error: windows::core::Error| match format.windows_extension() {
        Some(extension)
            if [
                WINCODEC_ERR_COMPONENTNOTFOUND,
                WINCODEC_ERR_COMPONENTINITIALIZEFAILURE,
                WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
            ]
            .contains(&error.code()) =>
        {
            CodecError::ExtensionMissing(extension)
        }
        _ => CodecError::Corrupt(error.message()),
    };

    // SAFETY: COM is initialized on this thread before it is used. It may already be initialized
    // in another mode, which works just as well here, so the result doesn't matter. It is never
    // uninitialized, because worker threads live as long as the app.
    let factory: IWICImagingFactory = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
    .map_err(to_error)?;

    // SAFETY: the stream doesn't copy `bytes`, but everything reading from it is dropped before
    // this function returns. Null pointers mean "no preference" and "whole image".
    unsafe {
        let stream = factory.CreateStream().map_err(to_error)?;
        stream.InitializeFromMemory(bytes).map_err(to_error)?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(to_error)?;
        let frame = decoder.GetFrame(0).map_err(to_error)?;

        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).map_err(to_error)?;
        let size = Size::new(width, height);
        check_size(size)?;

        let converter = factory.CreateFormatConverter().map_err(to_error)?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(to_error)?;
        let mut data = vec![0; size.rgba_len().ok_or(CodecError::TooLarge)?];
        converter
            .CopyPixels(ptr::null(), width * 4, &mut data)
            .map_err(to_error)?;
        Ok((
            PixelBuffer::from_rgba(size, data)?,
            color_profile(&factory, &frame),
        ))
    }
}

/// A missing or unreadable profile just means that colors are taken as sRGB.
fn color_profile(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<Vec<u8>> {
    // SAFETY: all output pointers refer to live local variables, and the buffer passed to
    // `GetProfileBytes` has the length that Windows reported for it.
    unsafe {
        let mut contexts = [Some(factory.CreateColorContext().ok()?)];
        let mut count = 0;
        frame.GetColorContexts(&mut contexts, &mut count).ok()?;
        let context = contexts[0].as_ref().filter(|_| count > 0)?;
        let mut length = 0;
        context.GetProfileBytes(&mut [], &mut length).ok()?;
        let mut profile = vec![0; length as usize];
        context.GetProfileBytes(&mut profile, &mut length).ok()?;
        (!profile.is_empty()).then_some(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EncodeOptions, Metadata, encode};

    /// PNG support is built into Windows, so this covers everything but the optional codecs.
    #[test]
    fn windows_decodes_pixels_with_straight_alpha() {
        let data = (0..15 * 7)
            .flat_map(|i| [i, 200, 255 - i, 40 + i])
            .collect();
        let image = PixelBuffer::from_rgba(Size::new(15, 7), data).unwrap();
        let options = EncodeOptions::new(Format::Png);
        let bytes = encode(&image, &Metadata::default(), options).unwrap();
        let (decoded, _) = decode(&bytes, Format::Png, |_| Ok(())).unwrap();
        assert_eq!(decoded, image);
    }

    #[test]
    fn unreadable_files_name_the_missing_extension() {
        let result = decode(b"not a photo at all", Format::Raw, |_| Ok(()));
        assert!(matches!(result, Err(CodecError::ExtensionMissing(_))));
    }
}
