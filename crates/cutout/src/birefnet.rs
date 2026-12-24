//! Runs BiRefNet (Zheng et al. 2024) part by part.
//!
//! The network has five blocks with deformable convolutions. Its file spells these out in a way
//! that needs 8 GB of memory, so [`Deformable`] takes their place. Going part by part also frees
//! memory in between, and allows cancelling.

use std::collections::HashMap;

use rten::{Model, NodeId, Value, ValueOrView};
use rten_gemm::GemmExecutor;
use rten_tensor::{NdTensor, prelude::*};

use crate::{
    CutoutError,
    deform::{Channels, Deformable},
    model::{Progress, unusable},
};

pub const SIDE: usize = 1024;

struct Block {
    /// As in the names of its values.
    name: &'static str,
    /// As in the names of its weights.
    weights: &'static str,
    /// An earlier result that isn't needed any more once this block is done.
    finishes: Option<&'static str>,
    /// How much of the work is done by then.
    progress: f32,
}

const BLOCKS: [Block; 5] = [
    Block {
        name: "/squeeze_module/squeeze_module.0",
        weights: "squeeze_module.0",
        finishes: None,
        progress: 0.4,
    },
    Block {
        name: "/decoder/decoder_block4",
        weights: "decoder.decoder_block4",
        finishes: None,
        progress: 0.42,
    },
    Block {
        name: "/decoder/decoder_block3",
        weights: "decoder.decoder_block3",
        finishes: Some(DETAILS[0]),
        progress: 0.46,
    },
    Block {
        name: "/decoder/decoder_block2",
        weights: "decoder.decoder_block2",
        finishes: Some(DETAILS[1]),
        progress: 0.56,
    },
    Block {
        name: "/decoder/decoder_block1",
        weights: "decoder.decoder_block1",
        finishes: Some(DETAILS[2]),
        progress: 0.85,
    },
];

/// What the first part passes on to later blocks, from coarse to fine.
const DETAILS: [&str; 3] = [
    "/Concat_6_output_0",
    "/Concat_4_output_0",
    "/Concat_2_output_0",
];

const CONVOLUTIONS: [&str; 4] = [
    "aspp1",
    "aspp_deforms.0",
    "aspp_deforms.1",
    "aspp_deforms.2",
];

/// The network computes the last step at full size from two results of different sizes.
const LAST: [&str; 2] = [
    "/decoder/decoder_block1/conv_out/Conv_output_0",
    "/decoder/ipt_blk1/conv_out/Conv_output_0",
];

/// The share of every pixel that belongs to the subject.
pub fn run(
    network: &Model,
    input: NdTensor<f32, 4>,
    progress: &mut Progress,
) -> Result<Vec<f32>, CutoutError> {
    let source = *network
        .input_ids()
        .first()
        .ok_or_else(|| unusable("it has no input"))?;
    let executor = GemmExecutor::new();
    let mut known = HashMap::from([(source, Value::from(input))]);
    for (index, block) in BLOCKS.iter().enumerate() {
        let name = block.name;
        let before = node(network, &format!("{name}/relu_in/Relu_output_0"))?;
        let mut wanted = vec![before];
        for convolution in CONVOLUTIONS {
            let start = format!("{name}/dec_att/{convolution}/atrous_conv");
            wanted.push(node(
                network,
                &format!("{start}/offset_conv/Conv_output_0"),
            )?);
            wanted.push(node(network, &format!("{start}/Mul_output_0"))?);
        }
        let details = if index == 0 { &DETAILS[..] } else { &[] };
        for detail in details {
            wanted.push(node(network, detail)?);
        }

        let mut results = compute(network, &known, &wanted)?.into_iter();
        let image = floats::<4>(results.next())?;
        let channels = Channels {
            values: image.permuted([0, 2, 3, 1]).to_vec(),
            channels: image.shape()[1],
            height: image.shape()[2],
            width: image.shape()[3],
        };
        let mut done = vec![(before, Value::from(image))];
        for convolution in CONVOLUTIONS {
            let offsets = floats::<4>(results.next())?.to_vec();
            let factors = floats::<4>(results.next())?.to_vec();
            let result = deformable(network, block, convolution)?
                .run(&executor, &channels, &offsets, &factors)?;
            let output = format!("{name}/dec_att/{convolution}/bn/BatchNormalization_output_0");
            done.push((node(network, &output)?, result.into()));
        }
        if index > 0 {
            // Only what later blocks refer to stays.
            let mut kept = vec![source];
            let finished = BLOCKS[..=index].iter().filter_map(|block| block.finishes);
            let finished = finished.collect::<Vec<_>>();
            for detail in DETAILS.iter().filter(|detail| !finished.contains(detail)) {
                kept.push(node(network, detail)?);
            }
            known.retain(|id, _| kept.contains(id));
        }
        for (detail, value) in details.iter().zip(results) {
            known.insert(node(network, detail)?, value);
        }
        known.extend(done);
        progress.report(block.progress)?;
    }

    let last = [node(network, LAST[0])?, node(network, LAST[1])?];
    let mut results = compute(network, &known, &last)?.into_iter();
    let (coarse, fine) = (floats::<4>(results.next())?, floats::<4>(results.next())?);
    let weights = floats::<4>(Some(constant(network, "decoder.conv_out1.0.weight")?))?.to_vec();
    let bias = floats::<1>(Some(constant(network, "decoder.conv_out1.0.bias")?))?.to_vec();
    let coarse_count = coarse.shape()[1];
    if weights.len() != coarse_count + fine.shape()[1] || bias.len() != 1 {
        return Err(unusable("its last step has another shape"));
    }
    let coarse_side = coarse.shape()[3];
    let coarse = weighted(&coarse, &weights[..coarse_count]);
    let fine = weighted(&fine, &weights[coarse_count..]);
    if coarse.len() != coarse_side * coarse_side || fine.len() != SIDE * SIDE || coarse_side < 2 {
        return Err(unusable("its output has another size"));
    }
    let coarse = enlarged(&coarse, coarse_side);
    let result = coarse
        .iter()
        .zip(&fine)
        .map(|(coarse, fine)| 1.0 / (1.0 + (-(coarse + fine + bias[0])).exp()));
    Ok(result.collect())
}

/// Together with the normalization that follows.
fn deformable(
    network: &Model,
    block: &Block,
    convolution: &str,
) -> Result<Deformable, CutoutError> {
    let inside = format!("{}.dec_att.{convolution}", block.weights);
    let weights = constant(
        network,
        &format!("{inside}.atrous_conv.regular_conv.weight"),
    )?;
    let mut weights = floats::<4>(Some(weights))?;
    let bias = format!(
        "{}/dec_att/{convolution}/atrous_conv/Constant_48_output_0",
        block.name
    );
    let bias = floats::<4>(Some(constant(network, &bias)?))?.to_vec();
    let numbers = |name: &str| {
        let value = constant(network, &format!("{inside}.bn.{name}"))?;
        Ok::<_, CutoutError>(floats::<1>(Some(value))?.to_vec())
    };
    let (scale, shift) = (numbers("weight")?, numbers("bias")?);
    let (mean, variance) = (numbers("running_mean")?, numbers("running_var")?);
    let outputs = weights.shape()[0];
    if [&bias, &scale, &shift, &mean, &variance]
        .iter()
        .any(|values| values.len() != outputs)
    {
        return Err(unusable("its normalization has another shape"));
    }
    let factors: Vec<f32> = scale
        .iter()
        .zip(&variance)
        .map(|(scale, variance)| scale / (variance + 1e-5).sqrt())
        .collect();
    for (output, factor) in factors.iter().enumerate() {
        weights
            .slice_mut(output)
            .apply(|weight: &f32| weight * factor);
    }
    let bias = (0..outputs)
        .map(|output| (bias[output] - mean[output]) * factors[output] + shift[output])
        .collect();
    Ok(Deformable { weights, bias })
}

fn node(network: &Model, name: &str) -> Result<NodeId, CutoutError> {
    network.node_id(name).map_err(unusable)
}

fn constant(network: &Model, name: &str) -> Result<Value, CutoutError> {
    let wanted = [node(network, name)?];
    let result = network.run(Vec::new(), &wanted, None).map_err(unusable)?;
    result
        .into_iter()
        .next()
        .ok_or_else(|| unusable("a result is missing"))
}

fn compute(
    network: &Model,
    known: &HashMap<NodeId, Value>,
    wanted: &[NodeId],
) -> Result<Vec<Value>, CutoutError> {
    let inputs = known
        .iter()
        .map(|(id, value)| (*id, ValueOrView::from(value.as_view())))
        .collect();
    network.run(inputs, wanted, None).map_err(unusable)
}

fn floats<const N: usize>(value: Option<Value>) -> Result<NdTensor<f32, N>, CutoutError> {
    value
        .ok_or_else(|| unusable("a result is missing"))?
        .try_into()
        .map_err(unusable)
}

/// The sum of all channels, each times its weight.
fn weighted(image: &NdTensor<f32, 4>, weights: &[f32]) -> Vec<f32> {
    let pixels = image.shape()[2] * image.shape()[3];
    let mut sums = vec![0.0; pixels];
    for (channel, weight) in image.to_vec().chunks(pixels.max(1)).zip(weights) {
        for (sum, value) in sums.iter_mut().zip(channel) {
            *sum += value * weight;
        }
    }
    sums
}

/// To the size of the output, so that the corners stay in the corners.
fn enlarged(small: &[f32], side: usize) -> Vec<f32> {
    let step = (side - 1) as f32 / (SIDE - 1) as f32;
    let place = |index: usize| {
        let position = index as f32 * step;
        let first = (position as usize).min(side - 2);
        (first, position - first as f32)
    };
    (0..SIDE * SIDE)
        .map(|index| {
            let ((x, right), (y, down)) = (place(index % SIDE), place(index / SIDE));
            let row = |y: usize| {
                let row = &small[y * side..][..side];
                row[x] * (1.0 - right) + row[x + 1] * right
            };
            row(y) * (1.0 - down) + row(y + 1) * down
        })
        .collect()
}
