//! Brings the small result of a network to the size of the image, following its edges.
//!
//! This is a guided filter (He, Sun, Tang 2010): around every pixel, the result is assumed to
//! depend linearly on the color, so it changes where the colors do.

use fast_image_resize::{PixelType, Resizer, images::Image, images::ImageRef};
use pixels::{Coverage, PixelBuffer};
use rayon::prelude::*;

use crate::{CutoutError, model::unusable};

/// The dependencies are worked out at this size at most.
const WORKING_SIDE: u32 = 1024;
/// How much colors must differ to count as an edge.
const SMOOTHNESS: f32 = 1e-4;
/// Below and above these, pixels count as entirely background or subject.
const CLEAR: (f32, f32) = (0.1, 0.8);

/// `found` has `side` times `side` values from 0 to 1, stretched over the image.
pub fn refine(image: &PixelBuffer, found: &[f32], side: u32) -> Result<Coverage, CutoutError> {
    let size = image.size();
    let scale = (WORKING_SIDE as f32 / size.width.max(size.height) as f32).min(1.0);
    let scaled = |side: u32| ((side as f32 * scale).round() as u32).max(1);
    let (width, height) = (scaled(size.width), scaled(size.height));

    let source = ImageRef::new(size.width, size.height, image.as_bytes(), PixelType::U8x4)
        .map_err(unusable)?;
    let mut guide = Image::new(width, height, PixelType::U8x4);
    Resizer::new()
        .resize(&source, &mut guide, None)
        .map_err(unusable)?;
    let found: Vec<u8> = found.iter().flat_map(|value| value.to_ne_bytes()).collect();
    let found = Image::from_vec_u8(side, side, found, PixelType::F32).map_err(unusable)?;
    let mut larger = Image::new(width, height, PixelType::F32);
    Resizer::new()
        .resize(&found, &mut larger, None)
        .map_err(unusable)?;
    let values = larger.buffer().as_chunks::<4>().0;

    // Reaches about as far as one value of the network is wide.
    let radius = (width.max(height) as f32 / side as f32 * 1.5).ceil() as usize + 1;
    let moments: Vec<[f32; 13]> = guide
        .buffer()
        .as_chunks::<4>()
        .0
        .par_iter()
        .zip(values)
        .map(|(pixel, value)| {
            let [r, g, b] = color(pixel);
            let v = f32::from_ne_bytes(*value);
            [
                r,
                g,
                b,
                v,
                r * r,
                r * g,
                r * b,
                g * g,
                g * b,
                b * b,
                r * v,
                g * v,
                b * v,
            ]
        })
        .collect();
    let lines: Vec<[f32; 4]> = means(&moments, width as usize, radius)
        .par_iter()
        .map(fitted)
        .collect();
    let lines = means(&lines, width as usize, radius);

    let (width, height) = (width as usize, height as usize);
    let mut result = vec![0; size.width as usize * size.height as usize];
    result
        .par_chunks_mut(size.width as usize)
        .zip(image.pixels().par_chunks(size.width as usize))
        .enumerate()
        .for_each(|(y, (target, pixels))| {
            let (top, bottom, down) = between(y, size.height as usize, height);
            for (x, (target, pixel)) in target.iter_mut().zip(pixels).enumerate() {
                let (left, right, across) = between(x, size.width as usize, width);
                let mix = |index: usize| {
                    let row = |y: usize| {
                        let row = &lines[y * width..];
                        row[left][index] * (1.0 - across) + row[right][index] * across
                    };
                    row(top) * (1.0 - down) + row(bottom) * down
                };
                let [r, g, b] = color(pixel);
                let value = mix(0) * r + mix(1) * g + mix(2) * b + mix(3);
                let value = (value - CLEAR.0) / (CLEAR.1 - CLEAR.0);
                *target = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
    Ok(Coverage::new(size, result)?)
}

fn color(pixel: &[u8; 4]) -> [f32; 3] {
    [pixel[0], pixel[1], pixel[2]].map(|channel| f32::from(channel) / 255.0)
}

/// The two positions out of `count` that lie around `index` out of `length`, and how close it is
/// to the second one.
fn between(index: usize, length: usize, count: usize) -> (usize, usize, f32) {
    let position = (index as f32 + 0.5) * count as f32 / length as f32 - 0.5;
    let position = position.clamp(0.0, (count - 1) as f32);
    let first = position as usize;
    (first, (first + 1).min(count - 1), position - first as f32)
}

/// Factors for red, green and blue and an offset that fit the averages best.
fn fitted(means: &[f32; 13]) -> [f32; 4] {
    let [r, g, b, v, rr, rg, rb, gg, gb, bb, rv, gv, bv] = *means;
    let (rr, gg, bb) = (
        rr - r * r + SMOOTHNESS,
        gg - g * g + SMOOTHNESS,
        bb - b * b + SMOOTHNESS,
    );
    let (rg, rb, gb) = (rg - r * g, rb - r * b, gb - g * b);
    let (rv, gv, bv) = (rv - r * v, gv - g * v, bv - b * v);
    // Cramer's rule.
    let (c0, c1, c2) = (gg * bb - gb * gb, gb * rb - rg * bb, rg * gb - gg * rb);
    let determinant = rr * c0 + rg * c1 + rb * c2;
    if determinant.abs() < 1e-14 {
        return [0.0, 0.0, 0.0, v];
    }
    let (c3, c4, c5) = (rr * bb - rb * rb, rg * rb - rr * gb, rr * gg - rg * rg);
    let factors = [
        (c0 * rv + c1 * gv + c2 * bv) / determinant,
        (c1 * rv + c3 * gv + c4 * bv) / determinant,
        (c2 * rv + c4 * gv + c5 * bv) / determinant,
    ];
    let offset = v - factors[0] * r - factors[1] * g - factors[2] * b;
    [factors[0], factors[1], factors[2], offset]
}

/// Averages over squares that reach `radius` in all directions.
fn means<const N: usize>(values: &[[f32; N]], width: usize, radius: usize) -> Vec<[f32; N]> {
    let height = values.len() / width;
    let across = row_means(values, width, radius);
    let down = row_means(&transposed(&across, width), height, radius);
    transposed(&down, height)
}

fn row_means<const N: usize>(values: &[[f32; N]], width: usize, radius: usize) -> Vec<[f32; N]> {
    let mut result = vec![[0.0; N]; values.len()];
    result
        .par_chunks_mut(width)
        .zip(values.par_chunks(width))
        .for_each(|(target, row)| {
            // Rounding errors would add up in 32 bits.
            let mut sums = [0.0_f64; N];
            let mut change = |value: &[f32; N], sign: f64| {
                for (sum, value) in sums.iter_mut().zip(value) {
                    *sum += f64::from(*value) * sign;
                }
                sums
            };
            for value in &row[..radius.min(width)] {
                change(value, 1.0);
            }
            for (x, target) in target.iter_mut().enumerate() {
                if let Some(value) = row.get(x + radius) {
                    change(value, 1.0);
                }
                let mut sums = change(&[0.0; N], 0.0);
                if let Some(value) = x.checked_sub(radius + 1).map(|x| &row[x]) {
                    sums = change(value, -1.0);
                }
                let count = (x + radius + 1).min(width) - x.saturating_sub(radius);
                *target = sums.map(|sum| (sum / count as f64) as f32);
            }
        });
    result
}

fn transposed<const N: usize>(values: &[[f32; N]], width: usize) -> Vec<[f32; N]> {
    let height = values.len() / width;
    let mut result = vec![[0.0; N]; values.len()];
    result
        .par_chunks_mut(height)
        .enumerate()
        .for_each(|(x, target)| {
            for (y, target) in target.iter_mut().enumerate() {
                *target = values[y * width + x];
            }
        });
    result
}
