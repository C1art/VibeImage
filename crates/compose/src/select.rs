use document::Point;
use pixels::PixelBuffer;

use crate::outline;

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
    outline::trace(&selected, image.size())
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
    use pixels::{Rgba8, Size};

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
}
