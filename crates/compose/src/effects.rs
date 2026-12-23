//! Outlines and shadows, which follow the visible shape of a layer.

use document::{Outline, Shadow};
use pixels::{BufferError, PixelBuffer, Rgba8};
use rayon::prelude::*;

use crate::{
    blend::{blend, premultiply, unpremultiply},
    blur,
};

/// Squared distance of pixels that nothing is near.
const FAR: f32 = 1e12;
/// Far beyond what the editor offers. Damaged projects can contain anything.
const MAX_WIDTH: f32 = 1000.0;

/// How far an outline reaches, in pixels of an image whose size was multiplied by `scale`.
pub(crate) fn outline_width(outline: &Outline, scale: f32) -> f32 {
    (outline.width * scale).clamp(0.0, MAX_WIDTH)
}

pub(crate) fn shadow_deviation(shadow: &Shadow, scale: f32) -> f32 {
    (shadow.blur * scale).clamp(0.0, blur::MAX_DEVIATION)
}

/// Draws a line of the given width around everything visible.
pub(crate) fn draw_outline(image: &mut PixelBuffer, width: f32, color: Rgba8) {
    let distances = squared_distances(image);
    let height = image.size().height as usize;
    let stride = image.size().width as usize;
    let Rgba8([r, g, b, a]) = color;
    image
        .pixels_mut()
        .par_chunks_mut(stride)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate() {
                // Distances are measured from the centers of pixels, half a pixel from the edge.
                let distance = distances[x * height + y].sqrt() - 0.5;
                let coverage = (width - distance + 0.5).clamp(0.0, 1.0);
                if coverage > 0.0 && pixel[3] < u8::MAX {
                    let line = [r, g, b, (f32::from(a) * coverage + 0.5) as u8];
                    let mixed = blend(
                        document::BlendMode::Normal,
                        premultiply(line),
                        premultiply(*pixel),
                    );
                    *pixel = unpremultiply(mixed);
                }
            }
        });
}

/// The shadow that an image casts, at the same position and size.
pub(crate) fn shadow(
    image: &PixelBuffer,
    deviation: f32,
    color: Rgba8,
) -> Result<PixelBuffer, BufferError> {
    let Rgba8([r, g, b, a]) = color;
    let mut result = PixelBuffer::filled(image.size(), Rgba8([r, g, b, 0]))?;
    result
        .pixels_mut()
        .par_iter_mut()
        .zip(image.pixels())
        .for_each(|(target, source)| {
            target[3] = ((u32::from(source[3]) * u32::from(a) + 127) / 255) as u8;
        });
    blur::blur(&mut result, deviation)?;
    Ok(result)
}

/// From every pixel to the nearest visible one, column by column.
///
/// Partly transparent pixels count as farther away, so that soft edges stay soft.
fn squared_distances(image: &PixelBuffer) -> Vec<f32> {
    let (width, height) = (image.size().width as usize, image.size().height as usize);
    let mut rows: Vec<f32> = image
        .pixels()
        .par_iter()
        .map(|pixel| match pixel[3] {
            0 => FAR,
            alpha => (1.0 - f32::from(alpha) / 255.0).powi(2),
        })
        .collect();
    rows.par_chunks_mut(width)
        .for_each_init(Envelope::default, |envelope, row| envelope.lower(row));
    let mut columns = vec![0.0; rows.len()];
    columns.par_chunks_mut(height).enumerate().for_each_init(
        Envelope::default,
        |envelope, (x, column)| {
            for (y, value) in column.iter_mut().enumerate() {
                *value = rows[y * width + x];
            }
            envelope.lower(column);
        },
    );
    columns
}

/// Exact distance transform along one line, after Felzenszwalb and Huttenlocher.
#[derive(Default)]
struct Envelope {
    /// Position and height of each parabola, and where it starts to be the lowest.
    parabolas: Vec<(f32, f32, f32)>,
}

impl Envelope {
    fn lower(&mut self, line: &mut [f32]) {
        self.parabolas.clear();
        for (position, &height) in line.iter().enumerate() {
            if height >= FAR {
                continue;
            }
            let position = position as f32;
            let mut start = f32::NEG_INFINITY;
            while let Some(&(other, other_height, other_start)) = self.parabolas.last() {
                start = ((height + position * position) - (other_height + other * other))
                    / (2.0 * (position - other));
                if start > other_start {
                    break;
                }
                self.parabolas.pop();
                start = f32::NEG_INFINITY;
            }
            self.parabolas.push((position, height, start));
        }
        if self.parabolas.is_empty() {
            return;
        }
        let mut current = 0;
        for (x, value) in line.iter_mut().enumerate() {
            let x = x as f32;
            while self
                .parabolas
                .get(current + 1)
                .is_some_and(|(_, _, start)| *start <= x)
            {
                current += 1;
            }
            let (position, height, _) = self.parabolas[current];
            *value = (x - position).powi(2) + height;
        }
    }
}

#[cfg(test)]
mod tests {
    use pixels::Size;

    use super::*;

    #[test]
    fn outlines_have_the_requested_width_in_every_direction() {
        let mut image = PixelBuffer::filled(Size::new(41, 41), Rgba8([9, 9, 9, 0])).unwrap();
        image.pixels_mut()[20 * 41 + 20] = [255; 4];
        draw_outline(&mut image, 10.0, Rgba8([255, 0, 0, 255]));
        let alpha = |x, y| image.get(x, y).unwrap().0[3];
        assert_eq!(image.get(20, 20), Some(Rgba8([255; 4])));
        assert_eq!(image.get(29, 20), Some(Rgba8([255, 0, 0, 255])));
        // Round, not square: ten pixels away along a diagonal is seven to the side.
        assert_eq!((alpha(27, 27), alpha(29, 29)), (255, 0));
        assert_eq!((alpha(20, 32), alpha(8, 20)), (0, 0));
        let total: u32 = image.pixels().iter().map(|p| u32::from(p[3])).sum();
        let area = total as f32 / 255.0;
        let expected = 10.5_f32.powi(2) * std::f32::consts::PI;
        assert!(
            (area - expected).abs() < 6.0,
            "{area} instead of {expected}"
        );
    }
}
