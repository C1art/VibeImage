use document::Point;
use pixels::{PixelBuffer, Size};
use rayon::prelude::*;

use crate::outline;

/// The outlines are drawn on screen all the time, so there can't be millions of points.
const MAX_POINTS: usize = 100_000;
const MAX_SMOOTHING: usize = 6;

/// Outlines, in pixels, of the area around `start` whose colors are similar to it.
///
/// `tolerance` ranges from 0 to 1. With `everywhere`, separate areas count too.
pub fn similar_area(
    image: &PixelBuffer,
    start: (u32, u32),
    tolerance: f32,
    everywhere: bool,
) -> Vec<Vec<Point>> {
    let Some(reference) = image.get(start.0, start.1) else {
        return Vec::new();
    };
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0) as u8;
    let is_similar = |pixel: &[u8; 4]| {
        // The color of invisible pixels doesn't matter.
        (pixel[3] == 0 && reference.0[3] == 0)
            || pixel
                .iter()
                .zip(reference.0)
                .all(|(a, b)| a.abs_diff(b) <= limit)
    };
    let pixels = image.pixels();
    let selected = if everywhere {
        pixels.iter().map(is_similar).collect()
    } else {
        flood(image, start, is_similar)
    };
    trace_smoothly(selected, image.size())
}

/// Traces an area. In noisy images, details are given up to keep the outlines manageable.
fn trace_smoothly(mut selected: Vec<bool>, size: Size) -> Vec<Vec<Point>> {
    let count = |outlines: &[Vec<Point>]| outlines.iter().map(Vec::len).sum::<usize>();
    let mut outlines = outline::trace(&selected, size);
    for _ in 0..MAX_SMOOTHING {
        if count(&outlines) <= MAX_POINTS {
            return outlines;
        }
        selected = smooth(&selected, size.width as usize);
        outlines = outline::trace(&selected, size);
    }
    // Whatever remains are mostly specks, so only the largest shapes stay.
    outlines.sort_by_key(|outline| std::cmp::Reverse(outline.len()));
    let mut total = 0;
    outlines
        .into_iter()
        .take_while(|outline| {
            let is_first = total == 0;
            total += outline.len();
            is_first || total <= MAX_POINTS
        })
        .collect()
}

/// Gives every pixel the state that most of the 3x3 pixels around it have.
fn smooth(selected: &[bool], width: usize) -> Vec<bool> {
    let rows: Vec<&[bool]> = selected.chunks_exact(width).collect();
    let mut result = vec![false; selected.len()];
    result
        .par_chunks_exact_mut(width)
        .enumerate()
        .for_each(|(y, target)| {
            let near_rows = &rows[y.saturating_sub(1)..(y + 2).min(rows.len())];
            for (x, target) in target.iter_mut().enumerate() {
                let columns = x.saturating_sub(1)..(x + 2).min(width);
                let near = near_rows.iter().flat_map(|row| &row[columns.clone()]);
                let count = near.filter(|state| **state).count();
                *target = count * 2 > near_rows.len() * columns.len();
            }
        });
    result
}

fn flood(
    image: &PixelBuffer,
    start: (u32, u32),
    is_similar: impl Fn(&[u8; 4]) -> bool,
) -> Vec<bool> {
    let (width, height) = (image.size().width as usize, image.size().height as usize);
    let pixels = image.pixels();
    let mut selected = vec![false; pixels.len()];
    let mut waiting = vec![(start.0 as usize, start.1 as usize)];
    while let Some((x, y)) = waiting.pop() {
        let row = y * width;
        let is_open =
            |x: usize, selected: &[bool]| !selected[row + x] && is_similar(&pixels[row + x]);
        if !is_open(x, &selected) {
            continue;
        }
        let mut left = x;
        while left > 0 && is_open(left - 1, &selected) {
            left -= 1;
        }
        let mut right = x + 1;
        while right < width && is_open(right, &selected) {
            right += 1;
        }
        selected[row + left..row + right].fill(true);
        for next in [y.checked_sub(1), Some(y + 1).filter(|y| *y < height)] {
            let Some(next) = next else { continue };
            let mut was_open = false;
            for x in left..right {
                let index = next * width + x;
                let open = !selected[index] && is_similar(&pixels[index]);
                if open && !was_open {
                    waiting.push((x, next));
                }
                was_open = open;
            }
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use pixels::Rgba8;

    use super::*;

    #[test]
    fn only_connected_pixels_are_selected_unless_asked_otherwise() {
        // Two white columns separated by a black one.
        let mut image = PixelBuffer::filled(Size::new(3, 4), Rgba8([255; 4])).unwrap();
        for y in 0..4 {
            image.pixels_mut()[y * 3 + 1] = [0, 0, 0, 255];
        }
        let connected = similar_area(&image, (0, 2), 0.1, false);
        assert_eq!(connected.len(), 1);
        assert!(connected[0].iter().all(|point| point.x <= 1.0));
        assert_eq!(similar_area(&image, (0, 2), 0.1, true).len(), 2);
        assert_eq!(similar_area(&image, (0, 2), 1.0, false)[0].len(), 4);
    }

    #[test]
    fn noise_never_yields_endless_outlines() {
        let mut state = 1_u32;
        let data = (0..1000 * 1000)
            .flat_map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [(state >> 24) as u8, 0, 0, 255]
            })
            .collect();
        let image = PixelBuffer::from_rgba(Size::new(1000, 1000), data).unwrap();
        let outlines = similar_area(&image, (500, 500), 0.4, true);
        let points: usize = outlines.iter().map(Vec::len).sum();
        assert!(!outlines.is_empty() && points <= MAX_POINTS, "{points}");
    }
}
