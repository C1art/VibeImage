//! Filling closed outlines, and finding the outlines of an area of pixels.

use document::Point;
use pixels::Size;
use rayon::prelude::*;

const LINES_PER_PIXEL: usize = 4;

/// How much of each pixel lies inside the outlines, from 0 to 1. Overlaps are holes.
pub(crate) fn coverage(outlines: &[Vec<Point>], size: Size) -> Vec<f32> {
    let edges: Vec<(Point, Point)> = outlines
        .iter()
        .flat_map(|outline| {
            let next = outline.iter().cycle().skip(1);
            outline.iter().copied().zip(next.copied())
        })
        .filter(|(a, b)| a.y != b.y && a.is_finite() && b.is_finite())
        .collect();
    let (width, height) = (size.width as usize, size.height as usize);
    // Each row lists the edges that touch it, or complex outlines would take forever.
    let mut rows: Vec<Vec<u32>> = vec![Vec::new(); height];
    for (index, (a, b)) in (0..).zip(&edges) {
        let limit = |y: f32| y.clamp(0.0, height as f32) as usize;
        for row in rows
            .iter_mut()
            .take((limit(a.y.max(b.y)) + 1).min(height))
            .skip(limit(a.y.min(b.y)))
        {
            row.push(index);
        }
    }

    let mut result = vec![0.0; width * height];
    result
        .par_chunks_mut(width)
        .zip(&rows)
        .enumerate()
        .for_each_init(Vec::new, |crossings, (y, (target, row))| {
            for line in 0..LINES_PER_PIXEL {
                let y = y as f32 + (line as f32 + 0.5) / LINES_PER_PIXEL as f32;
                crossings.clear();
                crossings.extend(row.iter().filter_map(|&index| {
                    let (a, b) = edges[index as usize];
                    ((a.y <= y) != (b.y <= y))
                        .then_some(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
                }));
                crossings.sort_by(f32::total_cmp);
                for span in crossings.as_chunks::<2>().0 {
                    fill_span(target, span[0], span[1]);
                }
            }
        });
    result
}

fn fill_span(row: &mut [f32], start: f32, end: f32) {
    let width = row.len() as f32;
    let (start, end) = (start.clamp(0.0, width), end.clamp(0.0, width));
    let first = start as usize;
    for (x, target) in (first..).zip(&mut row[first..end.ceil() as usize]) {
        let covered = end.min(x as f32 + 1.0) - start.max(x as f32);
        *target += covered.max(0.0) / LINES_PER_PIXEL as f32;
    }
}

/// Outlines along the edges of the selected pixels, in pixels.
pub(crate) fn trace(selected: &[bool], size: Size) -> Vec<Vec<Point>> {
    let (width, height) = (size.width as i32, size.height as i32);
    let is_selected = |x: i32, y: i32| {
        x >= 0 && y >= 0 && x < width && y < height && selected[(y * width + x) as usize]
    };
    // Every outline has edges along the top of some pixel, so starting there finds all of them.
    let mut visited = vec![false; selected.len()];
    let mut outlines = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let has_top_edge = is_selected(x, y) && !is_selected(x, y - 1);
            if !has_top_edge || visited[(y * width + x) as usize] {
                continue;
            }
            let mut outline = Vec::new();
            // Walks along the edges with the selected pixels on the right.
            let (mut px, mut py, mut dx, mut dy) = (x, y, 1, 0);
            loop {
                if (dx, dy) == (1, 0) {
                    let index = (py * width + px) as usize;
                    if visited[index] {
                        break;
                    }
                    visited[index] = true;
                }
                px += dx;
                py += dy;
                // The pixels ahead on both sides decide where the edge turns.
                let ahead = |side_x: i32, side_y: i32| {
                    let corner = |along: i32, side: i32| (along + side - 1) / 2;
                    is_selected(px + corner(dx, side_x), py + corner(dy, side_y))
                };
                let (left, right) = (ahead(dy, -dx), ahead(-dy, dx));
                let turn = if !right {
                    (-dy, dx)
                } else if left {
                    (dy, -dx)
                } else {
                    (dx, dy)
                };
                if turn != (dx, dy) {
                    outline.push(Point::new(px as f32, py as f32));
                    (dx, dy) = turn;
                }
            }
            outlines.push(outline);
        }
    }
    outlines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traced_outlines_fill_exactly_the_same_pixels() {
        // Noise has every combination of holes, islands and pixels that touch at a corner.
        let size = Size::new(37, 29);
        let mut state = 1_u32;
        for density in [2, 4, 7] {
            let selected: Vec<bool> = (0..37 * 29)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 16) % 8 < density
                })
                .collect();
            let filled = coverage(&trace(&selected, size), size);
            for (selected, covered) in selected.iter().zip(filled) {
                assert!((covered - f32::from(u8::from(*selected))).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn slanted_edges_cover_pixels_partially() {
        let triangle = vec![
            Point::new(0.0, 0.0),
            Point::new(8.0, 0.0),
            Point::new(0.0, 8.0),
        ];
        let filled = coverage(&[triangle], Size::new(8, 8));
        assert!((filled.iter().sum::<f32>() - 32.0).abs() < 0.2);
        assert!((filled[3 * 8 + 4] - 0.5).abs() < 0.13);
        assert_eq!((filled[0], filled[63]), (1.0, 0.0));
    }
}
