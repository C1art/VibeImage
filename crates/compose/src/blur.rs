use pixels::{BufferError, PixelBuffer};
use rayon::prelude::*;

use crate::blend::{Premultiplied, premultiply, unpremultiply};

pub(crate) const SHARPEN_DEVIATION: f32 = 1.2;
/// Far beyond what the editor offers. Damaged projects can contain anything.
pub(crate) const MAX_DEVIATION: f32 = 200.0;
const SHARPEN_STRENGTH: f32 = 2.0;

pub(crate) fn blur(image: &mut PixelBuffer, deviation: f32) -> Result<(), BufferError> {
    if deviation > 0.05 {
        let blurred = gaussian(image, deviation)?;
        image
            .pixels_mut()
            .par_iter_mut()
            .zip(blurred)
            .for_each(|(target, color)| *target = unpremultiply(color));
    }
    Ok(())
}

/// Unsharp masking: exaggerates the difference to a slightly blurred copy.
/// `scale` is the size of the image compared to the original.
pub(crate) fn sharpen(image: &mut PixelBuffer, amount: f32, scale: f32) -> Result<(), BufferError> {
    if amount <= 0.0 {
        return Ok(());
    }
    let blurred = gaussian(image, SHARPEN_DEVIATION * scale)?;
    image
        .pixels_mut()
        .par_iter_mut()
        .zip(blurred)
        .for_each(|(target, soft)| {
            let sharp = premultiply(*target);
            let alpha = sharp[3];
            let mut result = sharp;
            for channel in 0..3 {
                let difference = sharp[channel] - soft[channel];
                result[channel] =
                    (sharp[channel] + difference * amount * SHARPEN_STRENGTH).clamp(0.0, alpha);
            }
            *target = unpremultiply(result);
        });
    Ok(())
}

/// Three box blurs in a row come very close to a Gaussian, at a cost independent of its size.
fn gaussian(image: &PixelBuffer, deviation: f32) -> Result<Vec<Premultiplied>, BufferError> {
    let (width, height) = (image.size().width as usize, image.size().height as usize);
    // Needs sixteen bytes for every pixel, twice, which can be more than there is.
    let reserve = || {
        let mut space: Vec<Premultiplied> = Vec::new();
        space
            .try_reserve_exact(width * height)
            .map(|()| space)
            .map_err(|_| BufferError::TooLarge(image.size()))
    };
    let mut pixels = reserve()?;
    pixels.par_extend(image.pixels().par_iter().map(|&color| premultiply(color)));
    let mut spare = reserve()?;
    spare.resize(width * height, [0.0; 4]);
    spread(&mut pixels, &mut spare, width, deviation);
    Ok(pixels)
}

/// Blurs single values instead of colors.
pub(crate) fn blur_values(values: &mut [[f32; 1]], width: usize, deviation: f32) {
    let mut spare = vec![[0.0]; values.len()];
    spread(values, &mut spare, width, deviation);
}

fn spread<const N: usize>(
    pixels: &mut [[f32; N]],
    spare: &mut [[f32; N]],
    width: usize,
    deviation: f32,
) {
    let height = pixels.len() / width;
    let kernel = BoxKernel::with_variance(deviation * deviation / 3.0);
    // Blurring rows and then transposing, twice, covers both directions.
    blur_rows_and_transpose(pixels, spare, width, kernel);
    blur_rows_and_transpose(spare, pixels, height, kernel);
}

/// Averages the pixels up to `whole` steps away, plus a fraction of the next ones.
#[derive(Clone, Copy)]
struct BoxKernel {
    whole: isize,
    partial: f32,
}

impl BoxKernel {
    fn with_variance(variance: f32) -> Self {
        // A box of whole pixels has the variance radius * (radius + 1) / 3.
        let whole = ((variance * 12.0 + 1.0).sqrt() - 1.0) / 2.0;
        let whole = whole.floor();
        let length = 2.0 * whole + 1.0;
        let next = (whole + 1.0) * (whole + 1.0);
        let missing = variance * length - whole * (whole + 1.0) * length / 3.0;
        Self {
            whole: whole as isize,
            partial: missing / (2.0 * (next - variance)),
        }
    }
}

fn blur_rows_and_transpose<const N: usize>(
    pixels: &mut [[f32; N]],
    transposed: &mut [[f32; N]],
    width: usize,
    kernel: BoxKernel,
) {
    let height = pixels.len() / width;
    pixels.par_chunks_mut(width).for_each_init(
        || vec![[0.0; N]; width],
        |scratch, row| {
            for _ in 0..3 {
                box_blur(row, scratch, kernel);
                row.copy_from_slice(scratch);
            }
        },
    );
    transposed
        .par_chunks_mut(height)
        .enumerate()
        .for_each(|(x, column)| {
            for (y, target) in column.iter_mut().enumerate() {
                *target = pixels[y * width + x];
            }
        });
}

fn box_blur<const N: usize>(source: &[[f32; N]], target: &mut [[f32; N]], kernel: BoxKernel) {
    let BoxKernel { whole, partial } = kernel;
    let scale = 1.0 / (2.0 * (whole as f32 + partial) + 1.0);
    let last = source.len() as isize - 1;
    // Repeats the edge pixels outward, or borders would turn transparent.
    let at = |index: isize| source[index.clamp(0, last) as usize];

    // Running in f64 keeps errors from building up along long rows.
    let mut sum = [0.0_f64; N];
    for index in -whole..=whole {
        for (sum, channel) in sum.iter_mut().zip(at(index)) {
            *sum += f64::from(channel);
        }
    }
    for (index, target) in (0..).zip(target.iter_mut()) {
        let (before, after) = (at(index - whole - 1), at(index + whole + 1));
        for channel in 0..N {
            let edges = (before[channel] + after[channel]) * partial;
            target[channel] = ((sum[channel] as f32 + edges) * scale).max(0.0);
        }
        let leaving = at(index - whole);
        for channel in 0..N {
            sum[channel] += f64::from(after[channel]) - f64::from(leaving[channel]);
        }
    }
}

#[cfg(test)]
mod tests {
    use pixels::{Rgba8, Size};

    use super::*;

    #[test]
    fn blur_has_the_requested_width_in_both_directions() {
        // A single white pixel on black spreads into the blur's own shape.
        let size = Size::new(61, 41);
        let mut image = PixelBuffer::filled(size, Rgba8([0, 0, 0, 255])).unwrap();
        image.pixels_mut()[20 * 61 + 30] = [255; 4];
        let blurred = gaussian(&image, 3.0).unwrap();
        let (mut total, mut variance_x, mut variance_y) = (0.0, 0.0, 0.0);
        for (index, color) in blurred.iter().enumerate() {
            let (x, y) = ((index % 61) as f32 - 30.0, (index / 61) as f32 - 20.0);
            total += color[0];
            variance_x += color[0] * x * x;
            variance_y += color[0] * y * y;
        }
        assert!((total - 1.0).abs() < 1e-3, "{total}");
        assert!((variance_x.sqrt() - 3.0).abs() < 0.05, "{variance_x}");
        assert!((variance_y.sqrt() - 3.0).abs() < 0.05, "{variance_y}");
    }

    #[test]
    fn transparent_pixels_do_not_tint_their_surroundings() {
        let mut image = PixelBuffer::filled(Size::new(9, 9), Rgba8([0, 255, 0, 0])).unwrap();
        image.pixels_mut()[40] = [255, 0, 0, 255];
        blur(&mut image, 1.0).unwrap();
        for pixel in image.pixels().iter().filter(|pixel| pixel[3] > 0) {
            assert_eq!(pixel[..3], [255, 0, 0]);
        }
    }
}
