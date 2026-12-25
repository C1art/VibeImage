//! Deformable convolutions, which look at places that the network chooses for every pixel.
//!
//! Spelled out in standard operations, as ONNX files do, they take most of a network's time and
//! several gigabytes of memory. Working in strips needs neither.

use rayon::prelude::*;
use rten_gemm::{GemmExecutor, GemmInputA, GemmInputB, GemmOptions};
use rten_tensor::{NdTensor, NdTensorView, prelude::*};

use crate::{CutoutError, model::unusable};

/// How many places are looked at in one go.
const STRIP: usize = 400_000;

pub struct Deformable {
    /// By output, input, row and column.
    pub weights: NdTensor<f32, 4>,
    /// For every output.
    pub bias: Vec<f32>,
}

/// An image with its channels next to each other.
pub struct Channels {
    pub values: Vec<f32>,
    pub channels: usize,
    pub width: usize,
    pub height: usize,
}

impl Deformable {
    /// `offsets` says how far each place is moved, first all rows and columns of the first place.
    /// `factors` says how much each place counts.
    pub fn run(
        &self,
        executor: &GemmExecutor,
        image: &Channels,
        offsets: &[f32],
        factors: &[f32],
    ) -> Result<NdTensor<f32, 4>, CutoutError> {
        let [outputs, inputs, side, columns] = self.weights.shape();
        let (width, height) = (image.width, image.height);
        let (places, pixels) = (side * side, width * height);
        let fits = side == columns
            && inputs == image.channels
            && inputs * outputs * places * pixels > 0
            && image.values.len() == inputs * pixels
            && self.bias.len() == outputs
            && offsets.len() == 2 * places * pixels
            && factors.len() == places * pixels;
        if !fits {
            return Err(unusable("its shapes don't fit together"));
        }

        let sampled = places * inputs;
        let weights = self.weights.permuted([2, 3, 1, 0]).to_vec();
        let weights = NdTensorView::from_data([sampled, outputs], &weights[..]);
        let weights = executor.prepack_b(weights);

        let rows = (STRIP / (places * width)).clamp(1, height);
        let mut samples = vec![0.0; rows * width * sampled];
        let mut strip = vec![0.0; rows * width * outputs];
        let mut result = vec![0.0; outputs * pixels];
        for top in (0..height).step_by(rows) {
            let first = top * width;
            let count = rows.min(height - top) * width;
            let samples = &mut samples[..count * sampled];
            let strip = &mut strip[..count * outputs];
            samples
                .par_chunks_exact_mut(sampled)
                .enumerate()
                .for_each(|(index, samples)| {
                    let pixel = first + index;
                    let middle = side as f32 / 2.0 - 0.5;
                    for (place, sample) in samples.chunks_exact_mut(inputs).enumerate() {
                        let moved = |position: usize, inside: usize, axis: usize| {
                            let offset = offsets[(2 * place + axis) * pixels + pixel];
                            position as f32 + inside as f32 - middle + offset
                        };
                        let y = moved(pixel / width, place / side, 0);
                        let x = moved(pixel % width, place % side, 1);
                        image.sample(x, y, factors[place * pixels + pixel], sample);
                    }
                });
            executor
                .gemm(
                    strip,
                    GemmInputA::Unpacked(NdTensorView::from_data([count, sampled], &*samples)),
                    GemmInputB::Packed(&weights),
                    GemmOptions::default(),
                )
                .map_err(|error| unusable(format!("{error:?}")))?;
            result
                .par_chunks_exact_mut(pixels)
                .zip(&self.bias)
                .enumerate()
                .for_each(|(output, (result, bias))| {
                    let values = strip.iter().skip(output).step_by(outputs);
                    for (result, value) in result[first..first + count].iter_mut().zip(values) {
                        *result = value + bias;
                    }
                });
        }
        Ok(NdTensor::from_data([1, outputs, height, width], result))
    }
}

impl Channels {
    /// Between four pixels, times `factor`. Everything outside is 0.
    fn sample(&self, x: f32, y: f32, factor: f32, sample: &mut [f32]) {
        sample.fill(0.0);
        let (left, top) = (x.floor(), y.floor());
        let (right_share, bottom_share) = (x - left, y - top);
        let corners = [
            (0, 0, (1.0 - bottom_share) * (1.0 - right_share)),
            (1, 0, (1.0 - bottom_share) * right_share),
            (0, 1, bottom_share * (1.0 - right_share)),
            (1, 1, bottom_share * right_share),
        ];
        for (across, down, share) in corners {
            let inside = |start: f32, step: i64, length: usize| {
                let position = usize::try_from((start as i64).saturating_add(step)).ok()?;
                (position < length).then_some(position)
            };
            let column = inside(left, across, self.width);
            let row = inside(top, down, self.height);
            if let (Some(column), Some(row)) = (column, row) {
                let start = (row * self.width + column) * self.channels;
                let pixel = &self.values[start..start + self.channels];
                for (sum, value) in sample.iter_mut().zip(pixel) {
                    *sum += value * share * factor;
                }
            }
        }
    }
}
