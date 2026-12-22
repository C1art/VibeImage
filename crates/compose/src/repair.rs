//! Strokes that copy other parts of the image: cloning and healing.

use document::{CopySource, CopyStroke, Point};
use pixels::{PixelBuffer, Size};

use crate::retouch::cover;

type Color = [f32; 4];

/// Pixels around a healed spot that its new content has to fit to.
const RIM: i32 = 4;

/// The part of the image that a stroke touches, with some space around it.
#[derive(Clone, Copy)]
struct Bounds {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

pub(crate) fn apply(image: &mut PixelBuffer, copy: &CopyStroke) {
    let size = image.size();
    let mut coverage = vec![0.0_f32; image.pixels().len()];
    cover(&copy.stroke, size, &mut coverage, |value, covered| {
        *value = covered
    });
    let Some(bounds) = bounds(copy, &coverage, size) else {
        return;
    };
    let covered = |x: i32, y: i32| coverage[(y * size.width as i32 + x) as usize];
    let original = image.clone();
    let read = |x: i32, y: i32| -> Option<Color> {
        let inside = x >= 0 && y >= 0 && x < size.width as i32 && y < size.height as i32;
        inside.then(|| original.pixels()[(y * size.width as i32 + x) as usize].map(f32::from))
    };

    let (offset, correction) = match copy.source {
        CopySource::Offset(offset) => {
            // Anything farther is outside of every image.
            let whole = |distance: f32| distance.round().clamp(-1e6, 1e6) as i32;
            ((whole(offset.x), whole(offset.y)), None)
        }
        CopySource::Matching => {
            let Some(offset) = matching_offset(bounds, &covered, &read) else {
                return;
            };
            let differences = (0..bounds.width * bounds.height)
                .map(|index| {
                    let x = bounds.left + index % bounds.width;
                    let y = bounds.top + index / bounds.width;
                    if covered(x, y) > 0.0 {
                        return ([0.0; 4], 0.0);
                    }
                    match (read(x, y), read(x + offset.0, y + offset.1)) {
                        (Some(here), Some(there)) => {
                            (std::array::from_fn(|c| here[c] - there[c]), 1.0)
                        }
                        _ => ([0.0; 4], 0.0),
                    }
                })
                .collect();
            let filled = fill_gaps(differences, bounds.width as usize);
            (offset, Some(filled))
        }
    };

    let strength = f32::from(copy.stroke.color.0[3]) / 255.0;
    for y in 0..bounds.height {
        for x in 0..bounds.width {
            let (px, py) = (bounds.left + x, bounds.top + y);
            let amount = covered(px, py) * strength;
            let Some(mut source) = read(px + offset.0, py + offset.1).filter(|_| amount > 0.0)
            else {
                continue;
            };
            if let Some(correction) = &correction {
                let (difference, _) = correction[(y * bounds.width + x) as usize];
                for (channel, difference) in source.iter_mut().zip(difference) {
                    *channel = (*channel + difference).clamp(0.0, 255.0);
                }
            }
            let target = &mut image.pixels_mut()[(py * size.width as i32 + px) as usize];
            *target = mix(target.map(f32::from), source, amount);
        }
    }
}

/// Mixes straight colors, weighted by how visible they are.
fn mix(bottom: Color, top: Color, amount: f32) -> [u8; 4] {
    let (bottom_weight, top_weight) = (bottom[3] * (1.0 - amount), top[3] * amount);
    let alpha = bottom_weight + top_weight;
    if alpha <= 0.0 {
        return [0; 4];
    }
    let color = |c: usize| (bottom[c] * bottom_weight + top[c] * top_weight) / alpha;
    [color(0), color(1), color(2), alpha].map(|value| (value + 0.5) as u8)
}

fn bounds(copy: &CopyStroke, coverage: &[f32], size: Size) -> Option<Bounds> {
    let reach = copy.stroke.diameter / 2.0 + 1.0;
    let points = || copy.stroke.points.iter().filter(|point| point.is_finite());
    points().next()?;
    let edge = |value: fn(&Point) -> f32, side: u32| {
        let limit = |value: f32| value.clamp(0.0, side as f32) as i32;
        let min = points().map(value).fold(f32::INFINITY, f32::min) - reach;
        let max = points().map(value).fold(f32::NEG_INFINITY, f32::max) + reach;
        (limit(min - RIM as f32), limit(max.ceil() + RIM as f32))
    };
    let (left, right) = edge(|point| point.x, size.width);
    let (top, bottom) = edge(|point| point.y, size.height);
    let bounds = Bounds {
        left,
        top,
        width: right - left,
        height: bottom - top,
    };
    let is_empty = bounds.width <= 0 || bounds.height <= 0;
    (!is_empty && coverage.iter().any(|value| *value > 0.0)).then_some(bounds)
}

/// Finds the nearby place whose surroundings look most like those of the stroke.
fn matching_offset(
    bounds: Bounds,
    covered: &impl Fn(i32, i32) -> f32,
    read: &impl Fn(i32, i32) -> Option<Color>,
) -> Option<(i32, i32)> {
    let is_near_stroke = |x: i32, y: i32| {
        [(RIM, 0), (-RIM, 0), (0, RIM), (0, -RIM)]
            .iter()
            .any(|(dx, dy)| {
                let (x, y) = (x + dx, y + dy);
                let inside = x >= bounds.left
                    && y >= bounds.top
                    && x < bounds.left + bounds.width
                    && y < bounds.top + bounds.height;
                inside && covered(x, y) > 0.0
            })
    };
    let all_rim: Vec<(i32, i32)> = (bounds.top..bounds.top + bounds.height)
        .flat_map(|y| (bounds.left..bounds.left + bounds.width).map(move |x| (x, y)))
        .filter(|&(x, y)| covered(x, y) == 0.0 && is_near_stroke(x, y))
        .collect();
    // A few hundred samples describe the surroundings well enough.
    let step = all_rim.len().div_ceil(400).max(1);
    let rim: Vec<(i32, i32, Color)> = all_rim
        .into_iter()
        .step_by(step)
        .filter_map(|(x, y)| Some((x, y, read(x, y)?)))
        .collect();

    let mut best: Option<(f32, (i32, i32))> = None;
    for distance in [1.05_f32, 1.5, 2.2, 3.2] {
        for step in 0..24 {
            let angle = step as f32 / 24.0 * std::f32::consts::TAU;
            let offset = (
                (angle.cos() * distance * bounds.width as f32).round() as i32,
                (angle.sin() * distance * bounds.height as f32).round() as i32,
            );
            let corner = (bounds.left + offset.0, bounds.top + offset.1);
            let fits = read(corner.0, corner.1).is_some()
                && read(corner.0 + bounds.width - 1, corner.1 + bounds.height - 1).is_some();
            // Copying a part of the stroke itself would bring the blemish back.
            let overlaps = offset.0.abs() < bounds.width && offset.1.abs() < bounds.height;
            if !fits || overlaps {
                continue;
            }
            let difference: f32 = rim
                .iter()
                .filter_map(|&(x, y, here)| {
                    let there = read(x + offset.0, y + offset.1)?;
                    Some((0..4).map(|c| (here[c] - there[c]).powi(2)).sum::<f32>())
                })
                .sum();
            if best.is_none_or(|(smallest, _)| difference < smallest) {
                best = Some((difference, offset));
            }
        }
    }
    best.map(|(_, offset)| offset)
}

/// Continues known values smoothly into the pixels with weight 0.
///
/// Averages into ever smaller images until nothing is missing, then fills from those.
fn fill_gaps(values: Vec<(Color, f32)>, width: usize) -> Vec<(Color, f32)> {
    let height = values.len() / width;
    let is_complete = values.iter().all(|(_, weight)| *weight > 0.0);
    if is_complete || (width <= 1 && height <= 1) {
        return values;
    }
    let (small_width, small_height) = (width.div_ceil(2), height.div_ceil(2));
    let mut small = vec![([0.0; 4], 0.0); small_width * small_height];
    for (index, (color, weight)) in values.iter().enumerate() {
        let target = &mut small[index / width / 2 * small_width + index % width / 2];
        for (sum, channel) in target.0.iter_mut().zip(color) {
            *sum += channel * weight;
        }
        target.1 += weight;
    }
    for (color, weight) in small.iter_mut().filter(|(_, weight)| *weight > 0.0) {
        *color = color.map(|channel| channel / *weight);
        *weight = 1.0;
    }
    let small = fill_gaps(small, small_width);

    let mut values = values;
    for (index, value) in values.iter_mut().enumerate() {
        if value.1 == 0.0 {
            let x = ((index % width) as f32 - 0.5) / 2.0;
            let y = ((index / width) as f32 - 0.5) / 2.0;
            *value = (interpolate(&small, small_width, small_height, x, y), 1.0);
        }
    }
    values
}

fn interpolate(values: &[(Color, f32)], width: usize, height: usize, x: f32, y: f32) -> Color {
    let (left, top) = (x.floor(), y.floor());
    let (right_weight, bottom_weight) = (x - left, y - top);
    let at = |x: f32, y: f32| {
        let x = x.clamp(0.0, width as f32 - 1.0) as usize;
        let y = y.clamp(0.0, height as f32 - 1.0) as usize;
        values[y * width + x].0
    };
    let four = [
        at(left, top),
        at(left + 1.0, top),
        at(left, top + 1.0),
        at(left + 1.0, top + 1.0),
    ];
    std::array::from_fn(|c| {
        let upper = four[0][c] * (1.0 - right_weight) + four[1][c] * right_weight;
        let lower = four[2][c] * (1.0 - right_weight) + four[3][c] * right_weight;
        upper * (1.0 - bottom_weight) + lower * bottom_weight
    })
}

#[cfg(test)]
mod tests {
    use document::{Stroke, StrokeMode};
    use pixels::Rgba8;

    use super::*;

    fn copy(points: Vec<Point>, diameter: f32, source: CopySource) -> CopyStroke {
        CopyStroke {
            stroke: Stroke {
                mode: StrokeMode::Paint,
                points,
                diameter,
                hardness: 1.0,
                color: Rgba8([0, 0, 0, 255]),
            },
            source,
        }
    }

    #[test]
    fn healing_removes_a_blemish_from_a_gradient() {
        let size = Size::new(120, 90);
        let gradient = |x: u32, y: u32| [(x + 40) as u8, (y * 2) as u8, 90, 255];
        let data = (0..size.width * size.height)
            .flat_map(|i| {
                let (x, y) = (i % size.width, i / size.width);
                let is_blemish = x.abs_diff(60) < 5 && y.abs_diff(45) < 5;
                if is_blemish {
                    [0, 0, 0, 255]
                } else {
                    gradient(x, y)
                }
            })
            .collect();
        let mut image = PixelBuffer::from_rgba(size, data).unwrap();
        let spot = vec![Point::new(60.5, 45.5)];
        apply(&mut image, &copy(spot, 18.0, CopySource::Matching));
        for y in 0..size.height {
            for x in 0..size.width {
                let actual = image.get(x, y).unwrap().0;
                for (a, b) in actual.iter().zip(gradient(x, y)) {
                    assert!(a.abs_diff(b) <= 4, "{x},{y}: {actual:?}");
                }
            }
        }
    }

    #[test]
    fn cloning_copies_from_the_offset() {
        let mut image = PixelBuffer::filled(Size::new(40, 20), Rgba8([255; 4])).unwrap();
        for y in 5..15 {
            for x in 5..15 {
                image.pixels_mut()[y * 40 + x] = [200, 0, 0, 255];
            }
        }
        let offset = CopySource::Offset(Point::new(-20.0, 0.0));
        apply(&mut image, &copy(vec![Point::new(30.0, 10.0)], 6.0, offset));
        assert_eq!(image.get(30, 10), Some(Rgba8([200, 0, 0, 255])));
        assert_eq!(image.get(36, 10), Some(Rgba8([255; 4])));
    }
}
