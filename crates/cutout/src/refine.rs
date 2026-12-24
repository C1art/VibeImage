//! Finds how much of the subject is in every pixel of the image, from the small and blurry
//! result of a network.
//!
//! Around every pixel, this share is assumed to depend linearly on the color (Levin, Lischinski,
//! Weiss 2008), in larger squares as in He, Sun, Tang 2010. Among all such results, the one
//! closest to what the network found is wanted. That is a large system of linear equations,
//! solved with conjugate gradients.

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image, images::ImageRef,
};
use pixels::{Coverage, PixelBuffer};
use rayon::prelude::*;

use crate::{
    CutoutError,
    model::unusable,
    windows::{count, sums},
};

/// The equations are solved at this size at most. More takes longer without being better.
const WORKING_SIDE: u32 = 1536;
/// How far the squares reach, compared to the size of one value of the network.
const REACH: f32 = 2.5;
/// Colors must differ more than this to matter, to ignore noise.
const NOISE: f32 = 1e-6;
/// Between these, the network isn't sure.
const UNSURE: (f32, f32) = (0.02, 0.98);
/// How much the network's opinion counts where it is sure, and where it isn't.
const WEIGHTS: (f32, f32) = (1.0, 1e-3);
const STEPS: usize = 25;
/// Below and above these, pixels count as entirely background or subject.
const CLEAR: (f32, f32) = (0.04, 0.96);

/// `found` has `side` times `side` values from 0 to 1, stretched over the image.
///
/// `go_on` is asked in between whether to continue.
pub fn refine(
    image: &PixelBuffer,
    found: &[f32],
    side: u32,
    mut go_on: impl FnMut() -> Result<(), CutoutError>,
) -> Result<Coverage, CutoutError> {
    let size = image.size();
    let longest = size.width.max(size.height);
    let scale = (WORKING_SIDE as f32 / longest as f32).min(1.0);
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
    let smoothly = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new()
        .resize(&found, &mut larger, &smoothly)
        .map_err(unusable)?;
    let found: Vec<f32> = larger
        .buffer()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f32::from_ne_bytes(*value))
        .collect();

    let (width, height) = (width as usize, height as usize);
    let blur = width.max(height) as f32 / side as f32;
    let radius = ((blur * REACH).round() as usize).max(2);
    let colors = guide.buffer().as_chunks::<4>().0;
    let middle = middle(colors);
    let colors: Vec<[f32; 3]> = colors.iter().map(|pixel| color(pixel, middle)).collect();
    let trust = trust(&found, width, blur.ceil() as usize);
    go_on()?;
    let shares = solve(
        &Lines::new(&colors, width, radius),
        found,
        &trust,
        &mut go_on,
    )?;
    let lines = Lines::new(&colors, width, radius / 2).averages(&shares);
    go_on()?;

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
                let [r, g, b] = color(pixel, middle);
                let value = mix(0) * r + mix(1) * g + mix(2) * b + mix(3);
                let value = (value - CLEAR.0) / (CLEAR.1 - CLEAR.0);
                *target = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
    Ok(Coverage::new(size, result)?)
}

fn middle(pixels: &[[u8; 4]]) -> [f32; 3] {
    let sum = pixels.iter().fold([0_u64; 3], |[r, g, b], pixel| {
        [
            r + u64::from(pixel[0]),
            g + u64::from(pixel[1]),
            b + u64::from(pixel[2]),
        ]
    });
    sum.map(|sum| (sum as f64 / (pixels.len().max(1) * 255) as f64) as f32)
}

/// Differences to the average color keep rounding errors small.
fn color(pixel: &[u8; 4], middle: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|channel| f32::from(pixel[channel]) / 255.0 - middle[channel])
}

/// How much the network's opinion counts for every pixel. Pixels near unsure ones are unsure.
fn trust(found: &[f32], width: usize, radius: usize) -> Vec<f32> {
    let unsure: Vec<[f32; 1]> = found
        .iter()
        .map(|value| [f32::from(u8::from((UNSURE.0..=UNSURE.1).contains(value)))])
        .collect();
    sums(&unsure, width, radius)
        .iter()
        .map(|[unsure]| if *unsure > 0.5 { WEIGHTS.1 } else { WEIGHTS.0 })
        .collect()
}

/// The two positions out of `count` that lie around `index` out of `length`, and how close it is
/// to the second one.
fn between(index: usize, length: usize, count: usize) -> (usize, usize, f32) {
    let position = (index as f32 + 0.5) * count as f32 / length as f32 - 0.5;
    let position = position.clamp(0.0, (count - 1) as f32);
    let first = position as usize;
    (first, (first + 1).min(count - 1), position - first as f32)
}

/// Finds the lines that describe shares best, in the square around every pixel.
struct Lines<'a> {
    colors: &'a [[f32; 3]],
    width: usize,
    height: usize,
    radius: usize,
    /// The average color of every square, and the inverse of how its colors vary together.
    squares: Vec<([f32; 3], [f32; 6])>,
}

impl<'a> Lines<'a> {
    fn new(colors: &'a [[f32; 3]], width: usize, radius: usize) -> Self {
        let height = colors.len() / width;
        let products: Vec<[f32; 9]> = colors
            .par_iter()
            .map(|&[r, g, b]| [r, g, b, r * r, r * g, r * b, g * g, g * b, b * b])
            .collect();
        let squares = sums(&products, width, radius)
            .par_iter()
            .enumerate()
            .map(|(index, sums)| {
                let pixels = count(index, width, height, radius);
                let means = sums.map(|sum| f64::from(sum / pixels));
                let color = [means[0] as f32, means[1] as f32, means[2] as f32];
                (color, inverse(means))
            })
            .collect();
        Self {
            colors,
            width,
            height,
            radius,
            squares,
        }
    }

    fn count(&self, index: usize) -> f32 {
        count(index, self.width, self.height, self.radius)
    }

    /// Factors for red, green and blue and an offset for every square.
    fn fitted(&self, shares: &[f32]) -> Vec<[f32; 4]> {
        let products: Vec<[f32; 4]> = shares
            .par_iter()
            .zip(self.colors)
            .map(|(share, [r, g, b])| [share * r, share * g, share * b, *share])
            .collect();
        let mut lines = sums(&products, self.width, self.radius);
        lines
            .par_iter_mut()
            .zip(&self.squares)
            .enumerate()
            .for_each(|(index, (line, (mean, inverse)))| {
                let [r, g, b, share] = line.map(|sum| sum / self.count(index));
                let r = r - mean[0] * share;
                let g = g - mean[1] * share;
                let b = b - mean[2] * share;
                let [rr, rg, rb, gg, gb, bb] = inverse;
                let factors = [
                    rr * r + rg * g + rb * b,
                    rg * r + gg * g + gb * b,
                    rb * r + gb * g + bb * b,
                ];
                let offset =
                    share - factors[0] * mean[0] - factors[1] * mean[1] - factors[2] * mean[2];
                *line = [factors[0], factors[1], factors[2], offset];
            });
        lines
    }

    fn averages(&self, shares: &[f32]) -> Vec<[f32; 4]> {
        let mut lines = sums(&self.fitted(shares), self.width, self.radius);
        lines
            .par_iter_mut()
            .enumerate()
            .for_each(|(index, line)| *line = line.map(|sum| sum / self.count(index)));
        lines
    }

    /// How far every share is from what the lines of all squares around it say.
    fn errors(&self, shares: &[f32]) -> Vec<f32> {
        let whole = ((2 * self.radius + 1) * (2 * self.radius + 1)) as f32;
        sums(&self.fitted(shares), self.width, self.radius)
            .par_iter()
            .zip(self.colors)
            .zip(shares)
            .enumerate()
            .map(|(index, (([fr, fg, fb, offset], [r, g, b]), share))| {
                let expected = fr * r + fg * g + fb * b + offset;
                (self.count(index) * share - expected) / whole
            })
            .collect()
    }
}

/// From the averages of colors and their products.
fn inverse(means: [f64; 9]) -> [f32; 6] {
    let [r, g, b, rr, rg, rb, gg, gb, bb] = means;
    let noise = f64::from(NOISE);
    let (rr, gg, bb) = (rr - r * r + noise, gg - g * g + noise, bb - b * b + noise);
    let (rg, rb, gb) = (rg - r * g, rb - r * b, gb - g * b);
    let first = [gg * bb - gb * gb, gb * rb - rg * bb, rg * gb - gg * rb];
    let determinant = rr * first[0] + rg * first[1] + rb * first[2];
    // Rounding can only make it this small if all colors are the same.
    let factor = if determinant > noise * noise * noise / 2.0 {
        1.0 / determinant
    } else {
        0.0
    };
    [
        first[0],
        first[1],
        first[2],
        rr * bb - rb * rb,
        rg * rb - rr * gb,
        rr * gg - rg * rg,
    ]
    .map(|value| (value * factor) as f32)
}

/// Conjugate gradients with a diagonal preconditioner.
fn solve(
    lines: &Lines,
    found: Vec<f32>,
    trust: &[f32],
    go_on: &mut impl FnMut() -> Result<(), CutoutError>,
) -> Result<Vec<f32>, CutoutError> {
    let mut shares = found;
    // It starts at what the network found, so only the lines disagree.
    let mut remaining = lines.errors(&shares);
    remaining.par_iter_mut().for_each(|value| *value = -*value);
    let mut direction: Vec<f32> = remaining
        .iter()
        .zip(trust)
        .map(|(value, trust)| value / (1.0 + trust))
        .collect();
    let size = |remaining: &[f32]| -> f64 {
        remaining
            .par_iter()
            .zip(trust)
            .map(|(value, trust)| f64::from(value * value / (1.0 + trust)))
            .sum()
    };
    let mut current = size(&remaining);
    let enough = current * 1e-7;
    for _ in 0..STEPS {
        if current <= enough {
            break;
        }
        go_on()?;
        let mut change = lines.errors(&direction);
        change
            .par_iter_mut()
            .zip(&direction)
            .zip(trust)
            .for_each(|((change, direction), trust)| *change += direction * trust);
        let bend: f64 = change
            .par_iter()
            .zip(&direction)
            .map(|(change, direction)| f64::from(change * direction))
            .sum();
        if bend <= 0.0 {
            break;
        }
        let step = (current / bend) as f32;
        shares
            .par_iter_mut()
            .zip(&direction)
            .for_each(|(share, direction)| *share += step * direction);
        remaining
            .par_iter_mut()
            .zip(&change)
            .for_each(|(remaining, change)| *remaining -= step * change);
        let next = size(&remaining);
        let keep = (next / current) as f32;
        direction
            .par_iter_mut()
            .zip(&remaining)
            .zip(trust)
            .for_each(|((direction, remaining), trust)| {
                *direction = remaining / (1.0 + trust) + keep * *direction;
            });
        current = next;
    }
    shares
        .par_iter_mut()
        .for_each(|share| *share = share.clamp(0.0, 1.0));
    Ok(shares)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 480;
    const HEIGHT: usize = 360;
    const SIDE: usize = 120;

    /// A body with hairs that are two pixels wide, further apart than the network can tell.
    fn share(x: f32, y: f32) -> f32 {
        let body = 200.0 - x;
        let hair = if x < 300.0 {
            1.5 - ((y + x / 5.0) % 20.0 - 10.0).abs()
        } else {
            0.0
        };
        body.max(hair).clamp(0.0, 1.0)
    }

    #[test]
    fn hairs_are_found_although_the_network_only_sees_a_blur() {
        let places = || (0..WIDTH * HEIGHT).map(|i| ((i % WIDTH) as f32, (i / WIDTH) as f32));
        let truth: Vec<f32> = places().map(|(x, y)| share(x, y)).collect();
        let data = places()
            .zip(&truth)
            .flat_map(|((x, y), share)| {
                let mix = |front: f32, back: f32| (front * share + back * (1.0 - share)) as u8;
                [
                    mix(210.0, 40.0 + x / 10.0),
                    mix(130.0, 60.0),
                    mix(60.0, 130.0 + y / 8.0),
                    255,
                ]
            })
            .collect();
        let size = pixels::Size::new(WIDTH as u32, HEIGHT as u32);
        let image = PixelBuffer::from_rgba(size, data).unwrap();
        // One value for every 12 by 9 pixels around it, although there is one for 4 by 3.
        let found: Vec<f32> = (0..SIDE * SIDE)
            .map(|index| {
                let (left, top) = (index % SIDE * 4, index / SIDE * 3);
                let samples = (0..12 * 9).map(|i| {
                    let (x, y) = (left + i % 12, top + i / 12);
                    let x = x.saturating_sub(4).min(WIDTH - 1);
                    let y = y.saturating_sub(3).min(HEIGHT - 1);
                    truth[y * WIDTH + x]
                });
                samples.sum::<f32>() / 108.0
            })
            .collect();

        let refined = refine(&image, &found, SIDE as u32, || Ok(())).unwrap();
        // Where there are hairs, compared with only enlarging what was found.
        let (mut error, mut plain) = (0.0, 0.0);
        for y in 20..HEIGHT - 20 {
            for x in 205..290 {
                let index = y * WIDTH + x;
                error += (f32::from(refined.values()[index]) / 255.0 - truth[index]).abs();
                plain += (found[y / 3 * SIDE + x / 4] - truth[index]).abs();
            }
        }
        assert!(error < plain / 4.0, "{error} is not much less than {plain}");
        let at = |x: usize, y: usize| refined.values()[y * WIDTH + x];
        assert_eq!((at(100, 100), at(400, 100)), (255, 0));

        let cancelled = refine(&image, &found, SIDE as u32, || Err(CutoutError::Cancelled));
        assert!(matches!(cancelled, Err(CutoutError::Cancelled)));
    }
}
