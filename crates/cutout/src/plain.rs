//! Finds plain backgrounds from the colors at the edges of an image, without any model.

use pixels::{Coverage, PixelBuffer, Size};
use rayon::prelude::*;

/// Background colors that appear less often at the edges are ignored.
const MIN_SHARE: f32 = 0.02;
/// Unless this much of the edges has a background color, there is no plain background.
const MIN_PLAIN_EDGE: f32 = 0.25;
const MAX_COLORS: usize = 12;
/// How far from the background pixels may still be a mixture of both.
const SOFT_EDGE: usize = 2;
/// Lone groups of up to this many pixels belong to the background.
const SPECK: usize = 2;
/// Mixtures with more of the background than this disappear, so that less of its color shines
/// through at the edges.
const TRIMMED: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlainOptions {
    /// How far colors may differ from those at the edges, from 0 to 1.
    pub tolerance: f32,
    /// Also finds background that is surrounded by the subject.
    pub inside: bool,
}

/// `None` if there is no plain background, or nothing else.
pub fn find_on_plain(image: &PixelBuffer, options: PlainOptions) -> Option<Coverage> {
    let size = image.size();
    let tolerance = options.tolerance.clamp(0.0, 1.0);
    let colors = background_colors(image, tolerance)?;
    // Transparent pixels are background already.
    let distance = |pixel: &[u8; 4]| {
        if pixel[3] == 0 {
            return 0;
        }
        let distances = colors.iter().map(|color| difference(pixel, color));
        distances.min().unwrap_or(u8::MAX)
    };
    let distances: Vec<u8> = image.pixels().par_iter().map(distance).collect();
    let limit = (tolerance * 255.0) as u8;
    let edges = || edges(size).map(|(x, y)| y as usize * size.width as usize + x as usize);
    let plain = edges().filter(|index| distances[*index] <= limit).count();
    if (plain as f32) < edges().count() as f32 * MIN_PLAIN_EDGE {
        return None;
    }
    let is_background = if options.inside {
        distances.par_iter().map(|&value| value <= limit).collect()
    } else {
        reachable(&distances, limit, size.width as usize, edges().collect())
    };

    let count = is_background.par_iter().filter(|state| **state).count();
    let few = distances.len() / 1000;
    if count <= few || distances.len() - count <= few {
        return None;
    }
    let values = soften(&distances, &is_background, size.width as usize);
    Coverage::new(size, values).ok()
}

/// The most common color at the edges, and others like it, as in gradients.
fn background_colors(image: &PixelBuffer, tolerance: f32) -> Option<Vec<[u8; 3]>> {
    let edges = edges(image.size())
        .filter_map(|(x, y)| image.get(x, y))
        .filter(|color| color.0[3] > 0);
    let mut groups = vec![(0_u32, [0_u32; 3]); 1 << 12];
    let mut total = 0_u32;
    for color in edges {
        let [r, g, b, _] = color.0.map(usize::from);
        let (count, sums) = &mut groups[(r >> 4) << 8 | (g >> 4) << 4 | b >> 4];
        *count += 1;
        total += 1;
        for (sum, value) in sums.iter_mut().zip([r, g, b]) {
            *sum += value as u32;
        }
    }
    groups.retain(|(count, _)| *count > 0 && *count as f32 >= total as f32 * MIN_SHARE);
    groups.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    let mut candidates: Vec<[u8; 3]> = groups
        .iter()
        .map(|(count, sums)| sums.map(|sum| (sum / count) as u8))
        .collect();
    if candidates.is_empty() {
        // Everything at the edges is transparent already.
        return (total == 0).then(Vec::new);
    }
    let mut colors = vec![candidates.remove(0)];
    let reach = (tolerance * 2.0 * 255.0).clamp(16.0, 96.0) as u8;
    while colors.len() < MAX_COLORS {
        let is_like_known = |candidate: &[u8; 3]| {
            colors
                .iter()
                .any(|color| difference(candidate, color) <= reach)
        };
        let Some(index) = candidates.iter().position(is_like_known) else {
            break;
        };
        colors.push(candidates.remove(index));
    }
    Some(colors)
}

/// The largest difference of any channel.
fn difference(a: &[u8], b: &[u8; 3]) -> u8 {
    let differences = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
    differences.max().unwrap_or(0)
}

fn edges(Size { width, height }: Size) -> impl Iterator<Item = (u32, u32)> {
    let (right, bottom) = (width.saturating_sub(1), height.saturating_sub(1));
    (0..width)
        .flat_map(move |x| [(x, 0), (x, bottom)])
        .chain((0..height).flat_map(move |y| [(0, y), (right, y)]))
}

/// Everything within the limit that is connected to a pixel in `waiting`.
fn reachable(distances: &[u8], limit: u8, width: usize, mut waiting: Vec<usize>) -> Vec<bool> {
    let mut reached = vec![false; distances.len()];
    while let Some(index) = waiting.pop() {
        if reached[index] || distances[index] > limit {
            continue;
        }
        reached[index] = true;
        let x = index % width;
        let neighbors = [
            (x > 0).then(|| index - 1),
            (x + 1 < width).then(|| index + 1),
            index.checked_sub(width),
            Some(index + width).filter(|below| *below < distances.len()),
        ];
        waiting.extend(
            neighbors
                .into_iter()
                .flatten()
                .filter(|near| !reached[*near]),
        );
    }
    reached
}

/// Pixels next to the background are often a mixture. How much of the subject they have follows
/// from how different its own color is, which can be seen further inside.
fn soften(distances: &[u8], is_background: &[bool], width: usize) -> Vec<u8> {
    let height = distances.len() / width;
    let mut result = vec![0; distances.len()];
    result
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, target)| {
            let rows = y.saturating_sub(SOFT_EDGE)..(y + SOFT_EDGE + 1).min(height);
            for (x, target) in target.iter_mut().enumerate() {
                let index = y * width + x;
                if is_background[index] {
                    continue;
                }
                let columns = x.saturating_sub(SOFT_EDGE)..(x + SOFT_EDGE + 1).min(width);
                let near = |row: usize| row * width + columns.start..row * width + columns.end;
                let touches = rows
                    .clone()
                    .any(|row| is_background[near(row)].contains(&true));
                let is_speck = || {
                    let columns = x.saturating_sub(1)..(x + 2).min(width);
                    let rows = y.saturating_sub(1)..(y + 2).min(height);
                    let around = rows.flat_map(|y| &is_background[y * width..][columns.clone()]);
                    around.filter(|state| !**state).count() <= SPECK
                };
                *target = if touches && is_speck() {
                    // Compression leaves these around sharp edges.
                    0
                } else if touches {
                    let farthest = rows.clone().flat_map(|row| &distances[near(row)]).max();
                    let farthest = f32::from(farthest.copied().unwrap_or(1).max(1));
                    let share = f32::from(distances[index]) / farthest;
                    (((share - TRIMMED) / (1.0 - TRIMMED)).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                } else {
                    u8::MAX
                };
            }
        });
    result
}
