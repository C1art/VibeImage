use std::sync::Arc;

use pixels::{PixelBuffer, Size};
use rayon::prelude::*;

use crate::blend::{Premultiplied, premultiply, unpremultiply};

/// A layer's pixels with smaller versions of them, for scaling down without artifacts.
#[derive(Debug)]
pub(crate) struct Raster {
    /// Each level is half the size of the one before.
    levels: Vec<Arc<PixelBuffer>>,
}

impl Raster {
    pub fn new(pixels: Arc<PixelBuffer>) -> Self {
        Self {
            levels: vec![pixels],
        }
    }

    pub fn size(&self) -> Size {
        self.levels[0].size()
    }

    /// Creates the smaller versions needed to sample at `scale`, a factor below or above 1.
    pub fn prepare(&mut self, scale: f32) {
        for _ in self.levels.len()..=Self::level_for(scale) {
            let last = &self.levels[self.levels.len() - 1];
            if last.size().width <= 1 && last.size().height <= 1 {
                break;
            }
            self.levels.push(Arc::new(halved(last)));
        }
    }

    pub fn sampler(&self, scale: f32) -> Sampler<'_> {
        let level = Self::level_for(scale).min(self.levels.len() - 1);
        let pixels = &self.levels[level];
        let (full, size) = (self.size(), pixels.size());
        Sampler {
            pixels: pixels.pixels(),
            width: size.width as i32,
            height: size.height as i32,
            scale_x: size.width as f32 / full.width as f32,
            scale_y: size.height as f32 / full.height as f32,
        }
    }

    /// The smallest level that still has at least one pixel per target pixel.
    pub fn level_for(scale: f32) -> usize {
        // The tolerance keeps rounding errors from picking the blurrier level.
        (1.0 / scale.clamp(1e-4, 1.0)).log2().mul_add(1.0, 1e-3) as usize
    }
}

pub(crate) struct Sampler<'a> {
    pixels: &'a [[u8; 4]],
    width: i32,
    height: i32,
    scale_x: f32,
    scale_y: f32,
}

impl<'a> Sampler<'a> {
    /// The pixels of one row in full size. `None` if only a smaller version is at hand.
    ///
    /// Empty outside of the image.
    pub fn unscaled_row(&self, y: i64) -> Option<&'a [[u8; 4]]> {
        if self.scale_x != 1.0 || self.scale_y != 1.0 {
            return None;
        }
        let width = self.width as usize;
        let row = usize::try_from(y)
            .ok()
            .filter(|y| *y < self.height as usize);
        Some(row.map_or(&[], |y| &self.pixels[y * width..][..width]))
    }

    /// Interpolated color at a position in full size pixels; transparent outside.
    pub fn sample(&self, x: f32, y: f32) -> Premultiplied {
        let x = x * self.scale_x - 0.5;
        let y = y * self.scale_y - 0.5;
        let (left, top) = (x.floor(), y.floor());
        let (right_weight, bottom_weight) = (x - left, y - top);
        let (left, top) = (left as i32, top as i32);

        // Unscaled images at whole positions are common, and need just one pixel.
        if right_weight < 1e-4 && bottom_weight < 1e-4 {
            let is_inside = left >= 0 && top >= 0 && left < self.width && top < self.height;
            return if is_inside {
                premultiply(self.pixels[(top * self.width + left) as usize])
            } else {
                [0.0; 4]
            };
        }
        let mut result = [0.0; 4];
        for (dx, dy, weight) in [
            (0, 0, (1.0 - right_weight) * (1.0 - bottom_weight)),
            (1, 0, right_weight * (1.0 - bottom_weight)),
            (0, 1, (1.0 - right_weight) * bottom_weight),
            (1, 1, right_weight * bottom_weight),
        ] {
            let (px, py) = (left.saturating_add(dx), top.saturating_add(dy));
            let is_inside = px >= 0 && py >= 0 && px < self.width && py < self.height;
            if weight > 1e-4 && is_inside {
                let color = premultiply(self.pixels[(py * self.width + px) as usize]);
                for (sum, channel) in result.iter_mut().zip(color) {
                    *sum += channel * weight;
                }
            }
        }
        result
    }
}

pub(crate) fn halved(image: &PixelBuffer) -> PixelBuffer {
    let source = image.size();
    let size = Size::new(source.width.div_ceil(2), source.height.div_ceil(2));
    let stride = source.width as usize;
    let pixels = image.pixels();
    let mut data = vec![0; size.width as usize * size.height as usize * 4];
    data.par_chunks_mut(size.width as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let top = &pixels[y * 2 * stride..][..stride];
            let bottom_row = (y * 2 + 1).min(source.height as usize - 1);
            let bottom = &pixels[bottom_row * stride..][..stride];
            for (x, target) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (left, right) = (x * 2, (x * 2 + 1).min(stride - 1));
                let four = [top[left], top[right], bottom[left], bottom[right]];
                *target = average(four);
            }
        });
    // The length matches by construction.
    PixelBuffer::from_rgba(size, data).unwrap_or_else(|_| image.clone())
}

fn average(colors: [[u8; 4]; 4]) -> [u8; 4] {
    let mut sum = [0.0; 4];
    for color in colors {
        for (sum, channel) in sum.iter_mut().zip(premultiply(color)) {
            *sum += channel / 4.0;
        }
    }
    unpremultiply(sum)
}
