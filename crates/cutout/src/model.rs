//! Neural networks that find the subject of a photo.

use fast_image_resize::{PixelType, Resizer, images::Image, images::ImageRef};
use pixels::{Coverage, PixelBuffer};
use rten::{ModelOptions, OpRegistry, Value, op_registry};
use rten_tensor::{NdTensor, prelude::*};

use crate::{CutoutError, quantized::split_weights, refine::refine};

/// What the networks were trained with: mean and deviation of each color channel.
const NORMALIZATION: [(f32, f32); 3] = [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)];

/// A network that isn't part of the app and has to be downloaded.
///
/// It takes a square image, normalized as above, and answers with one value per pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub file_name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    /// In hexadecimal.
    pub sha256: &'static str,
    /// Side of the image it takes.
    side: u32,
}

/// A small version of U²-Net (Apache License 2.0, <https://github.com/xuebinqin/U-2-Net>).
pub const SILUETA: Model = Model {
    file_name: "silueta.onnx",
    url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/silueta.onnx",
    bytes: 44_173_029,
    sha256: "75da6c8d2f8096ec743d071951be73b4a8bc7b3e51d9a6625d63644f90ffeedb",
    side: 320,
};

impl Model {
    /// Takes seconds. `file` is the content of the model's file. `None` if nothing stands out.
    pub fn find_subject(
        &self,
        file: Vec<u8>,
        image: &PixelBuffer,
    ) -> Result<Option<Coverage>, CutoutError> {
        let input = self.input(image)?;
        let network = ModelOptions::with_ops(operations())
            .load(split_weights(file)?)
            .map_err(unusable)?;
        let (Some(&source), Some(&target)) =
            (network.input_ids().first(), network.output_ids().first())
        else {
            return Err(unusable("it has no input or output"));
        };
        let output = network
            .run(vec![(source, Value::from(input).into())], &[target], None)
            .map_err(unusable)?;
        let output: NdTensor<f32, 4> = output
            .into_iter()
            .next()
            .ok_or_else(|| unusable("it has no output"))?
            .try_into()
            .map_err(unusable)?;
        let pixels = self.side as usize * self.side as usize;
        let mut found = output.to_vec();
        if found.len() < pixels || found.iter().any(|value| !value.is_finite()) {
            return Err(unusable("its output makes no sense"));
        }
        found.truncate(pixels);
        spread(&mut found);
        let found = refine(image, &found, self.side)?;
        let visible = found.values().iter().filter(|value| **value > 127).count();
        Ok((visible > found.values().len() / 1000).then_some(found))
    }

    fn input(&self, image: &PixelBuffer) -> Result<NdTensor<f32, 4>, CutoutError> {
        let size = image.size();
        let source = ImageRef::new(size.width, size.height, image.as_bytes(), PixelType::U8x4)
            .map_err(unusable)?;
        let mut small = Image::new(self.side, self.side, PixelType::U8x4);
        Resizer::new()
            .resize(&source, &mut small, None)
            .map_err(unusable)?;
        // Networks don't know transparency, so it becomes white.
        let on_white = |pixel: &[u8; 4], channel: usize| {
            let alpha = f32::from(pixel[3]) / 255.0;
            f32::from(pixel[channel]) / 255.0 * alpha + 1.0 - alpha
        };
        let pixels = small.buffer().as_chunks::<4>().0;
        let brightest = pixels
            .iter()
            .flat_map(|pixel| (0..3).map(|channel| on_white(pixel, channel)))
            .fold(1e-6, f32::max);
        let values = NORMALIZATION
            .iter()
            .enumerate()
            .flat_map(|(channel, (mean, deviation))| {
                pixels
                    .iter()
                    .map(move |pixel| (on_white(pixel, channel) / brightest - mean) / deviation)
            })
            .collect::<Vec<_>>();
        let side = self.side as usize;
        Ok(NdTensor::from_data([1, 3, side, side], values))
    }
}

/// Only what the models above need, which keeps the app smaller.
fn operations() -> OpRegistry {
    op_registry!(
        Add,
        Cast,
        Concat,
        ConvInteger,
        DynamicQuantizeLinear,
        MaxPool,
        Mul,
        Relu,
        Reshape,
        Resize,
        Sigmoid
    )
}

/// Networks are rarely entirely sure, so the lowest value becomes 0 and the highest 1.
fn spread(values: &mut [f32]) {
    let (low, high) = values
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), value| {
            (low.min(*value), high.max(*value))
        });
    let range = (high - low).max(1e-6);
    for value in values {
        *value = (*value - low) / range;
    }
}

pub(crate) fn unusable(reason: impl ToString) -> CutoutError {
    CutoutError::Model(reason.to_string())
}
