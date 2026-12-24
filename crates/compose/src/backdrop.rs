//! What may be behind the visible part of a layer.

use document::Layer;
use pixels::{BufferError, PixelBuffer};
use rayon::prelude::*;

use crate::{
    Composer,
    blend::{Premultiplied, premultiply, unpremultiply},
    blur,
};

/// The longest side of an image divided by how far from the subject its colors still count as
/// part of it.
const MARGIN: f32 = 400.0;

impl Composer {
    /// The parts of a layer that its mask hides, spread over those that it shows.
    ///
    /// It has the size of the layer's content, and the look of its adjustments.
    pub fn backdrop(&mut self, layer: &Layer) -> Result<PixelBuffer, BufferError> {
        let mut layer = layer.clone();
        let visible = self.thumbnail(&layer, u32::MAX)?;
        layer.mask = None;
        let mut image = self.thumbnail(&layer, u32::MAX)?;
        let width = image.size().width as usize;

        let mut shares: Vec<[f32; 1]> = visible
            .pixels()
            .par_iter()
            .map(|pixel| [f32::from(pixel[3]) / 255.0])
            .collect();
        drop(visible);
        let margin = (width.max(image.size().height as usize) as f32 / MARGIN).max(1.5);
        blur::blur_values(&mut shares, width, margin.min(blur::MAX_DEVIATION));
        let mut known: Vec<Premultiplied> = image
            .pixels()
            .par_iter()
            .zip(shares)
            .map(|(pixel, [share])| {
                let kept = (1.0 - share * 10.0).max(0.0);
                premultiply(*pixel).map(|channel| channel * kept)
            })
            .collect();
        if known.par_iter().all(|color| color[3] <= 0.0) {
            return Ok(image);
        }
        fill_gaps(&mut known, width);
        image
            .pixels_mut()
            .par_iter_mut()
            .zip(known)
            .for_each(|(pixel, color)| {
                // Where the layer itself is transparent, there is nothing to fill.
                let alpha = pixel[3];
                *pixel = unpremultiply(color);
                pixel[3] = alpha;
            });
        Ok(image)
    }
}

/// Makes everything opaque, with the colors of what is closest.
fn fill_gaps(colors: &mut [Premultiplied], width: usize) {
    let height = colors.len() / width;
    if colors.len() <= 1 {
        return;
    }
    let (columns, rows) = (width.div_ceil(2), height.div_ceil(2));
    let mut half = vec![[0.0; 4]; columns * rows];
    half.par_chunks_mut(columns)
        .zip(colors.par_chunks(2 * width))
        .for_each(|(target, rows)| {
            for (x, target) in target.iter_mut().enumerate() {
                let mut sum = [0.0; 4];
                for row in rows.chunks(width) {
                    for color in &row[2 * x..(2 * x + 2).min(width)] {
                        for (sum, channel) in sum.iter_mut().zip(color) {
                            *sum += channel;
                        }
                    }
                }
                // A single known pixel is as good as four of them.
                let scale = 1.0 / sum[3].max(1.0);
                *target = sum.map(|sum| sum * scale);
            }
        });
    fill_gaps(&mut half, columns);
    colors
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            // The closer of the two neighbors counts three times as much.
            let near = |position: usize, count: usize| {
                let other = if position.is_multiple_of(2) {
                    (position / 2).saturating_sub(1)
                } else {
                    (position / 2 + 1).min(count - 1)
                };
                [(position / 2, 0.75), (other, 0.25)]
            };
            let rows = near(y, rows);
            for (x, color) in row.iter_mut().enumerate() {
                let missing = 1.0 - color[3];
                if missing <= 0.0 {
                    continue;
                }
                for (row, down) in rows {
                    for (column, across) in near(x, columns) {
                        let from = half[row * columns + column];
                        for (channel, from) in color.iter_mut().zip(from) {
                            *channel += from * missing * down * across;
                        }
                    }
                }
            }
        });
}
