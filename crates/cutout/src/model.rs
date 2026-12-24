//! Neural networks that find the subject of a photo.

use fast_image_resize::{PixelType, Resizer, images::Image, images::ImageRef};
use pixels::{Coverage, PixelBuffer};
use rten::{ModelOptions, OpRegistry, Value, op_registry};
use rten_tensor::{NdTensor, prelude::*};

use crate::{CutoutError, birefnet, quantized::split_weights, refine::refine};

/// What the networks were trained with: mean and deviation of each color channel.
const NORMALIZATION: [(f32, f32); 3] = [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)];

/// A network that isn't part of the app and has to be downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub file_name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    /// In hexadecimal.
    pub sha256: &'static str,
    /// How many bytes it takes to run, roughly.
    pub memory: u64,
    network: Network,
}

/// They take a square image, normalized as above, and answer with one value per pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Network {
    Silueta,
    BiRefNet,
}

/// A small version of U²-Net (Apache License 2.0, <https://github.com/xuebinqin/U-2-Net>).
pub const SILUETA: Model = Model {
    file_name: "silueta.onnx",
    url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/silueta.onnx",
    bytes: 44_173_029,
    sha256: "75da6c8d2f8096ec743d071951be73b4a8bc7b3e51d9a6625d63644f90ffeedb",
    memory: 500_000_000,
    network: Network::Silueta,
};

/// Much better, but slower (MIT License,
/// <https://github.com/ZhengPeng7/BiRefNet>).
pub const BIREFNET: Model = Model {
    file_name: "birefnet-lite.onnx",
    url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/BiRefNet-general-bb_swin_v1_tiny-epoch_232.onnx",
    bytes: 224_005_088,
    sha256: "5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333",
    memory: 1_700_000_000,
    network: Network::BiRefNet,
};

/// Gets the share of the work that is done, and returns whether to go on.
pub struct Progress<'a>(pub &'a mut dyn FnMut(f32) -> bool);

impl Progress<'_> {
    pub(crate) fn report(&mut self, share: f32) -> Result<(), CutoutError> {
        (self.0)(share).then_some(()).ok_or(CutoutError::Cancelled)
    }
}

impl Model {
    /// Takes seconds. `file` is the content of the model's file. `None` if nothing stands out.
    pub fn find_subject(
        &self,
        file: Vec<u8>,
        image: &PixelBuffer,
        mut progress: Progress,
    ) -> Result<Option<Coverage>, CutoutError> {
        let side = self.side();
        let input = self.input(image)?;
        let file = match self.network {
            Network::Silueta => split_weights(file)?,
            Network::BiRefNet => file,
        };
        let network = ModelOptions::with_ops(operations())
            .load(file)
            .map_err(unusable)?;
        progress.report(0.05)?;
        let found = match self.network {
            Network::Silueta => {
                let mut found = saliency(&network, input)?;
                found.truncate(side as usize * side as usize);
                spread(&mut found);
                found
            }
            Network::BiRefNet => birefnet::run(&network, input, &mut progress)?,
        };
        drop(network);
        if found.len() != side as usize * side as usize
            || found.iter().any(|value| !value.is_finite())
        {
            return Err(unusable("its output makes no sense"));
        }
        progress.report(0.9)?;
        let found = refine(image, &found, side, || progress.report(0.9))?;
        let visible = found.values().iter().filter(|value| **value > 127).count();
        Ok((visible > found.values().len() / 1000).then_some(found))
    }

    /// Of the image that the network takes.
    const fn side(&self) -> u32 {
        match self.network {
            Network::Silueta => 320,
            Network::BiRefNet => birefnet::SIDE as u32,
        }
    }

    fn input(&self, image: &PixelBuffer) -> Result<NdTensor<f32, 4>, CutoutError> {
        let side = self.side();
        let size = image.size();
        let source = ImageRef::new(size.width, size.height, image.as_bytes(), PixelType::U8x4)
            .map_err(unusable)?;
        let mut small = Image::new(side, side, PixelType::U8x4);
        Resizer::new()
            .resize(&source, &mut small, None)
            .map_err(unusable)?;
        // Networks don't know transparency, so it becomes white.
        let on_white = |pixel: &[u8; 4], channel: usize| {
            let alpha = f32::from(pixel[3]) / 255.0;
            f32::from(pixel[channel]) / 255.0 * alpha + 1.0 - alpha
        };
        let pixels = small.buffer().as_chunks::<4>().0;
        // As each of them was trained.
        let brightest = match self.network {
            Network::Silueta => pixels
                .iter()
                .flat_map(|pixel| (0..3).map(|channel| on_white(pixel, channel)))
                .fold(1e-6, f32::max),
            Network::BiRefNet => 1.0,
        };
        let values = NORMALIZATION
            .iter()
            .enumerate()
            .flat_map(|(channel, (mean, deviation))| {
                pixels
                    .iter()
                    .map(move |pixel| (on_white(pixel, channel) / brightest - mean) / deviation)
            })
            .collect::<Vec<_>>();
        let side = side as usize;
        Ok(NdTensor::from_data([1, 3, side, side], values))
    }
}

fn saliency(network: &rten::Model, input: NdTensor<f32, 4>) -> Result<Vec<f32>, CutoutError> {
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
    Ok(output.to_vec())
}

/// Only what the models above need, which keeps the app smaller.
fn operations() -> OpRegistry {
    op_registry!(
        Add,
        BatchNormalization,
        Cast,
        Clip,
        Concat,
        ConstantOfShape,
        Conv,
        ConvInteger,
        Div,
        DynamicQuantizeLinear,
        Equal,
        Erf,
        Expand,
        Floor,
        Gather,
        GatherND,
        GlobalAveragePool,
        Identity,
        LayerNormalization,
        MatMul,
        MaxPool,
        Mod,
        Mul,
        Not,
        Pad,
        Relu,
        Reshape,
        Resize,
        ScatterND,
        Shape,
        Sigmoid,
        Slice,
        Softmax,
        Split,
        Sub,
        Sum,
        Transpose,
        Unsqueeze,
        Where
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
