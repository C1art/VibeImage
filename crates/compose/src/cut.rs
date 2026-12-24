//! What the shape of a mask leaves of a layer, with clean edges.

use std::{ops::Range, sync::Arc};

use document::MaskEdges;
use pixels::{BufferError, Coverage, PixelBuffer, Size};
use rayon::prelude::*;

use crate::blur;

/// The longest side of an image divided by how far colors are looked for, first for colors in
/// general and then for details.
const COARSE_REACH: usize = 40;
const FINE_REACH: usize = 650;
/// Edges of small images can be soft over a large part of them.
const MIN_REACH: usize = 24;
/// The first step works on squares of pixels, and looks this many of them far.
const CELLS: usize = 6;
/// Rows that are worked on together.
const STRIP: usize = 128;

/// The shape at the size of a level.
pub(crate) struct Cut {
    shape: Arc<Coverage>,
    edges: MaskEdges,
    pub visible: Arc<Coverage>,
    /// The layer without the colors of its old background.
    pub colors: Option<Arc<PixelBuffer>>,
}

impl Cut {
    pub fn is_for(&self, shape: &Arc<Coverage>, edges: MaskEdges) -> bool {
        self.edges == edges && self.has_shape(shape)
    }

    fn has_shape(&self, shape: &Arc<Coverage>) -> bool {
        Arc::ptr_eq(&self.shape, shape) || self.shape == *shape
    }

    /// `known` is what there was before, for the same pixels.
    pub fn new(
        known: Option<Self>,
        pixels: &PixelBuffer,
        shape: &Arc<Coverage>,
        edges: MaskEdges,
        scale: f32,
    ) -> Result<Self, BufferError> {
        let fitting = if shape.size() == pixels.size() {
            Arc::clone(shape)
        } else {
            Arc::new(stretched(shape, pixels.size())?)
        };
        let colors = known
            .filter(|known| known.has_shape(shape))
            .and_then(|known| known.colors);
        let colors = match colors {
            Some(colors) if edges.cleans_colors => Some(colors),
            None if edges.cleans_colors => Some(Arc::new(without_background(pixels, &fitting)?)),
            _ => None,
        };
        let shift = edges.shift * scale;
        let softness = (edges.softness * scale).clamp(0.0, blur::MAX_DEVIATION);
        let visible = if shift == 0.0 && softness <= 0.05 {
            fitting
        } else {
            Arc::new(reshaped(&fitting, shift, softness)?)
        };
        Ok(Self {
            shape: Arc::clone(shape),
            edges,
            visible,
            colors,
        })
    }
}

/// Every pixel gets the average of what it stands for.
fn stretched(shape: &Coverage, size: Size) -> Result<Coverage, BufferError> {
    let spans = |length: u32, available: u32| -> Vec<Range<usize>> {
        let ratio = f64::from(available) / f64::from(length.max(1));
        let last = available.saturating_sub(1) as usize;
        (0..length)
            .map(|index| {
                let first = ((f64::from(index) * ratio + 1e-3) as usize).min(last);
                let end = (f64::from(index + 1) * ratio - 1e-3).ceil() as usize;
                first..end.clamp(first + 1, last + 1)
            })
            .collect()
    };
    let columns = spans(size.width, shape.size().width);
    let rows = spans(size.height, shape.size().height);
    let stride = shape.size().width as usize;
    let mut result = vec![0; size.width as usize * size.height as usize];
    result
        .par_chunks_mut(size.width.max(1) as usize)
        .zip(rows)
        .for_each(|(target, rows)| {
            for (target, columns) in target.iter_mut().zip(&columns) {
                let sum: u64 = rows
                    .clone()
                    .flat_map(|row| &shape.values()[row * stride..][columns.clone()])
                    .map(|value| u64::from(*value))
                    .sum();
                let count = (rows.len() * columns.len()) as u64;
                *target = ((sum + count / 2) / count) as u8;
            }
        });
    Coverage::new(size, result)
}

/// Moves the edges by `shift` pixels, then blurs them.
fn reshaped(shape: &Coverage, shift: f32, softness: f32) -> Result<Coverage, BufferError> {
    let width = shape.size().width as usize;
    let mut values: Vec<[f32; 1]> = shape
        .values()
        .par_iter()
        .map(|value| [f32::from(*value) / 255.0])
        .collect();
    if shift != 0.0 {
        // Growing is what shrinking does to everything around it.
        let flip = |value: f32| if shift > 0.0 { 1.0 - value } else { value };
        values
            .par_iter_mut()
            .for_each(|[value]| *value = flip(*value));
        let distance = shift.abs().min(blur::MAX_DEVIATION);
        // A blurred edge tells how far away it is, and follows a smooth line.
        let deviation = distance.max(0.7);
        let mut blurred = values.clone();
        blur::blur_values(&mut blurred, width, deviation);
        let strength = distance.min(1.0);
        values
            .par_iter_mut()
            .zip(blurred)
            .for_each(|([value], [blurred])| {
                let inside = distance_inside(blurred) * deviation;
                let kept = (inside - distance + 0.5).clamp(0.0, 1.0);
                *value = flip(*value * (1.0 - strength + strength * kept));
            });
    }
    if softness > 0.05 {
        blur::blur_values(&mut values, width, softness);
    }
    let values = values
        .par_iter()
        .map(|[value]| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect();
    Coverage::new(shape.size(), values)
}

/// How far a place is from a straight edge that was blurred, in standard deviations of the blur.
/// Approximates the inverse of the normal distribution.
fn distance_inside(blurred: f32) -> f32 {
    let share = blurred.clamp(1e-4, 1.0 - 1e-4);
    (share / (1.0 - share)).ln() / 1.702
}

/// Sums of colors times how much each counts, and of the latter. First for the subject, then for
/// the background.
type Sums = [f32; 8];

/// Finds the colors that partly visible pixels had before the background shone through, in the
/// manner of Forte 2021: the average of the subject nearby, corrected by what is left over.
fn without_background(image: &PixelBuffer, shape: &Coverage) -> Result<PixelBuffer, BufferError> {
    let width = image.size().width as usize;
    let height = image.size().height as usize;
    let longest = width.max(height);
    let cell = (longest / COARSE_REACH).max(MIN_REACH) / CELLS;
    let reach = (longest / FINE_REACH).max(2);
    let coarse = Coarse::new(image, shape, cell);

    let mut result = image.clone();
    result
        .pixels_mut()
        .par_chunks_mut(STRIP * width)
        .enumerate()
        .for_each(|(index, target)| {
            let top = index * STRIP;
            let rows = target.len() / width;
            let shares = &shape.values()[top * width..][..rows * width];
            // Most of an image is either subject or background.
            if shares.iter().all(|share| *share == u8::MAX) {
                return;
            }
            let start = top.saturating_sub(reach);
            let end = (top + rows + reach).min(height);
            let first: Vec<Sums> = (start * width..end * width)
                .map(|index| {
                    let share = f32::from(shape.values()[index]) / 255.0;
                    let pixel = &image.pixels()[index];
                    let (front, back) = coarse.at(index % width, index / width).colors();
                    let front = corrected(pixel, share, front, back);
                    weighted(front, back, share * f32::from(pixel[3]) / 255.0, pixel[3])
                })
                .collect();
            let sums = sums_around(&first, width, reach);
            for (index, (pixel, share)) in target.iter_mut().zip(shares).enumerate() {
                if *share == u8::MAX {
                    continue;
                }
                let place = (top - start) * width + index;
                let sums = if sums[place][3] > 1e-3 {
                    Averages(sums[place])
                } else {
                    coarse.at(index % width, top + index / width)
                };
                if sums.0[3] <= 1e-6 {
                    continue;
                }
                let (front, back) = sums.colors();
                let color = corrected(pixel, f32::from(*share) / 255.0, front, back);
                for (channel, value) in pixel.iter_mut().zip(color) {
                    *channel = (value * 255.0 + 0.5) as u8;
                }
            }
        });
    Ok(result)
}

struct Averages(Sums);

impl Averages {
    /// Of the subject and the background.
    fn colors(&self) -> ([f32; 3], [f32; 3]) {
        let [r, g, b, count, back_r, back_g, back_b, back_count] = self.0;
        let average = |color: [f32; 3], count: f32| color.map(|sum| sum / count.max(1e-6));
        (
            average([r, g, b], count),
            average([back_r, back_g, back_b], back_count),
        )
    }
}

fn weighted(front: [f32; 3], back: [f32; 3], share: f32, alpha: u8) -> Sums {
    let rest = f32::from(alpha) / 255.0 - share;
    let ([r, g, b], [back_r, back_g, back_b]) = (front, back);
    [
        r * share,
        g * share,
        b * share,
        share,
        back_r * rest,
        back_g * rest,
        back_b * rest,
        rest,
    ]
}

/// What `front` must become so that the mixture with `back` is closer to the pixel.
fn corrected(pixel: &[u8; 4], share: f32, front: [f32; 3], back: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|channel| {
        let mixed = front[channel] * share + back[channel] * (1.0 - share);
        let missing = f32::from(pixel[channel]) / 255.0 - mixed;
        (front[channel] + share * missing).clamp(0.0, 1.0)
    })
}

/// The colors around every place, for squares of pixels.
struct Coarse {
    sums: Vec<Sums>,
    cell: usize,
    columns: usize,
    rows: usize,
}

impl Coarse {
    fn new(image: &PixelBuffer, shape: &Coverage, cell: usize) -> Self {
        let width = image.size().width as usize;
        let columns = width.div_ceil(cell);
        let mut sums = vec![[0.0; 8]; columns * (image.size().height as usize).div_ceil(cell)];
        sums.par_chunks_mut(columns)
            .zip(image.pixels().par_chunks(cell * width))
            .zip(shape.values().par_chunks(cell * width))
            .for_each(|((sums, pixels), shares)| {
                for (index, (pixel, share)) in pixels.iter().zip(shares).enumerate() {
                    let color = [0, 1, 2].map(|channel| f32::from(pixel[channel]) / 255.0);
                    let share = f32::from(*share) / 255.0 * f32::from(pixel[3]) / 255.0;
                    let values = weighted(color, color, share, pixel[3]);
                    let sum = &mut sums[index % width / cell];
                    for (sum, value) in sum.iter_mut().zip(values) {
                        *sum += value;
                    }
                }
            });
        let rows = sums.len() / columns;
        Self {
            sums: sums_around(&sums, columns, CELLS),
            cell,
            columns,
            rows,
        }
    }

    fn at(&self, x: usize, y: usize) -> Averages {
        let place = |position: usize, count: usize| {
            let position = (position as f32 + 0.5) / self.cell as f32 - 0.5;
            let position = position.clamp(0.0, (count - 1) as f32);
            let first = position as usize;
            (first, (first + 1).min(count - 1), position - first as f32)
        };
        let (left, right, across) = place(x, self.columns);
        let (top, bottom, down) = place(y, self.rows);
        let cell = |x: usize, y: usize| &self.sums[y * self.columns + x];
        let corners = [
            (cell(left, top), (1.0 - across) * (1.0 - down)),
            (cell(right, top), across * (1.0 - down)),
            (cell(left, bottom), (1.0 - across) * down),
            (cell(right, bottom), across * down),
        ];
        let mut result = [0.0; 8];
        for (sums, share) in corners {
            for (result, sum) in result.iter_mut().zip(sums) {
                *result += sum * share;
            }
        }
        Averages(result)
    }
}

/// Adds up the square around every place that reaches `radius` in all directions.
fn sums_around(values: &[Sums], width: usize, radius: usize) -> Vec<Sums> {
    let height = values.len() / width;
    let mut across = vec![[0.0; 8]; values.len()];
    for (target, row) in across.chunks_mut(width).zip(values.chunks(width)) {
        let mut sum = [0.0; 8];
        for value in &row[..radius.min(width)] {
            change(&mut sum, value, 1.0);
        }
        for (x, target) in target.iter_mut().enumerate() {
            if let Some(value) = row.get(x + radius) {
                change(&mut sum, value, 1.0);
            }
            *target = sum.map(|sum| sum as f32);
            if let Some(x) = x.checked_sub(radius) {
                change(&mut sum, &row[x], -1.0);
            }
        }
    }
    let mut result = vec![[0.0; 8]; values.len()];
    let mut sums = vec![[0.0; 8]; width];
    let mut change_row = |y: usize, sign: f64, target: Option<&mut [Sums]>| {
        if let Some(row) = across.get(y * width..(y + 1) * width) {
            for (sum, value) in sums.iter_mut().zip(row) {
                change(sum, value, sign);
            }
        }
        for (target, sum) in target.into_iter().flatten().zip(&sums) {
            *target = sum.map(|sum| sum as f32);
        }
    };
    for y in 0..radius.min(height) {
        change_row(y, 1.0, None);
    }
    for (y, target) in result.chunks_mut(width).enumerate() {
        change_row(y + radius, 1.0, Some(target));
        if let Some(y) = y.checked_sub(radius) {
            change_row(y, -1.0, None);
        }
    }
    result
}

/// Rounding errors would add up in 32 bits.
fn change(sum: &mut [f64; 8], value: &Sums, sign: f64) {
    for (sum, value) in sum.iter_mut().zip(value) {
        *sum += f64::from(*value) * sign;
    }
}
