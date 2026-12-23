use std::ops::Range;

use document::{Mask, Obscure, Point, Region, Retouch, Stroke, StrokeMode};
use pixels::{BufferError, Coverage, PixelBuffer, Rgba8, Size};
use rayon::prelude::*;

use crate::{
    PixelArea,
    blend::{premultiply, unpremultiply},
    blur,
    region::{self, RegionCoverage},
    repair,
};

/// The pixels that a retouch can change.
pub(crate) fn bounds(retouch: &Retouch, size: Size) -> PixelArea {
    match retouch {
        Retouch::Stroke(stroke) => stroke_bounds(stroke, size),
        Retouch::Copy(copy) => stroke_bounds(&copy.stroke, size),
        Retouch::Clear(region) | Retouch::Fill { region, .. } | Retouch::Obscure { region, .. } => {
            region::bounds(region, size)
        }
        Retouch::Keep(_) => PixelArea::whole(size),
    }
}

pub(crate) fn stroke_bounds(stroke: &Stroke, size: Size) -> PixelArea {
    let area = PixelArea::around(stroke.points.iter().copied())
        .expanded(stroke.diameter / 2.0 + 2.0)
        .intersection(PixelArea::whole(size));
    match &stroke.clip {
        Some(clip) => area.intersection(region::bounds(clip, size)),
        None => area,
    }
}

pub(crate) fn apply(image: &mut PixelBuffer, retouch: &Retouch) -> Result<(), BufferError> {
    let area = bounds(retouch, image.size());
    if area.is_empty() {
        return Ok(());
    }
    match retouch {
        Retouch::Stroke(stroke) => apply_stroke(image, stroke),
        Retouch::Clear(region) => change_region(image, region, area, |pixel, coverage| {
            pixel[3] = scale_alpha(pixel[3], 1.0 - coverage);
        }),
        Retouch::Keep(region) => change_region(image, region, area, |pixel, coverage| {
            pixel[3] = scale_alpha(pixel[3], coverage);
        }),
        Retouch::Copy(copy) => repair::apply(image, copy),
        Retouch::Fill { region, color } => {
            change_region(image, region, area, |pixel, coverage| {
                paint(pixel, *color, coverage);
            });
        }
        Retouch::Obscure { region, how } => obscure(image, region, *how, area)?,
    }
    Ok(())
}

/// The same retouch on an image whose size has been multiplied by `scale`.
pub(crate) fn scaled(retouch: &Retouch, scale: Point) -> Retouch {
    let mean = (scale.x + scale.y) / 2.0;
    match retouch {
        Retouch::Stroke(stroke) => Retouch::Stroke(scaled_stroke(stroke, scale).into()),
        Retouch::Clear(region) => Retouch::Clear(scaled_region(region, scale)),
        Retouch::Keep(region) => Retouch::Keep(scaled_region(region, scale)),
        Retouch::Copy(copy) => {
            let source = match copy.source {
                document::CopySource::Offset(Point { x, y }) => {
                    document::CopySource::Offset(Point::new(x * scale.x, y * scale.y))
                }
                matching => matching,
            };
            let stroke = scaled_stroke(&copy.stroke, scale);
            Retouch::Copy(document::CopyStroke { stroke, source }.into())
        }
        Retouch::Fill { region, color } => Retouch::Fill {
            region: scaled_region(region, scale),
            color: *color,
        },
        Retouch::Obscure { region, how } => Retouch::Obscure {
            region: scaled_region(region, scale),
            how: match how {
                Obscure::Pixelate(side) => Obscure::Pixelate(side * mean),
                Obscure::Blur(deviation) => Obscure::Blur(deviation * mean),
            },
        },
    }
}

fn scaled_stroke(stroke: &Stroke, scale: Point) -> Stroke {
    placed_stroke(stroke, scale, Point::default())
}

pub(crate) fn placed_stroke(stroke: &Stroke, scale: Point, origin: Point) -> Stroke {
    let place = |p: &Point| Point::new(p.x * scale.x - origin.x, p.y * scale.y - origin.y);
    Stroke {
        points: stroke.points.iter().map(place).collect(),
        diameter: stroke.diameter * (scale.x + scale.y) / 2.0,
        clip: stroke.clip.as_ref().map(|clip| Region {
            shape: clip.shape.clone(),
            corners: clip.corners.each_ref().map(place),
        }),
        ..*stroke
    }
}

fn scaled_region(region: &Region, scale: Point) -> Region {
    Region {
        shape: region.shape.clone(),
        corners: region
            .corners
            .map(|corner| Point::new(corner.x * scale.x, corner.y * scale.y)),
    }
}

/// `origin` is where the image starts within the content, whose size is `content` after having
/// been multiplied by `scale`.
pub(crate) fn apply_mask(
    image: &mut PixelBuffer,
    mask: &Mask,
    content: Size,
    scale: Point,
    origin: Point,
) {
    let is_plain = mask.strokes.is_empty() && mask.shape.is_none();
    if !mask.enabled || (is_plain && !mask.starts_hidden) {
        return;
    }
    let mut visibility = match &mask.shape {
        Some(shape) => stretched(shape, content, image.size(), origin),
        None => {
            let start = if mask.starts_hidden { 0.0 } else { 1.0 };
            vec![start; image.pixels().len()]
        }
    };
    for stroke in &mask.strokes {
        let target = match stroke.mode {
            StrokeMode::Paint => 1.0,
            StrokeMode::Erase => 0.0,
        };
        let strength = f32::from(stroke.color.0[3]) / 255.0;
        cover(
            &placed_stroke(stroke, scale, origin),
            image.size(),
            &mut visibility,
            |value, coverage| {
                *value += (target - *value) * coverage * strength;
            },
        );
    }
    image
        .pixels_mut()
        .par_iter_mut()
        .zip(visibility)
        .for_each(|(pixel, visibility)| pixel[3] = scale_alpha(pixel[3], visibility));
}

/// The part of `shape`, stretched to the size of the content, that an image of `size` at `origin`
/// covers. Every pixel gets the average of what it stands for.
fn stretched(shape: &Coverage, content: Size, size: Size, origin: Point) -> Vec<f32> {
    let spans = |length: u32, origin: f32, content: u32, available: u32| -> Vec<Range<usize>> {
        let ratio = f64::from(available) / f64::from(content.max(1));
        let last = available.saturating_sub(1) as usize;
        (0..length)
            .map(|index| {
                let start = f64::from(index) + f64::from(origin);
                let first = ((start * ratio + 1e-3) as usize).min(last);
                let end = ((start + 1.0) * ratio - 1e-3).ceil() as usize;
                first..end.clamp(first + 1, last + 1)
            })
            .collect()
    };
    let columns = spans(size.width, origin.x, content.width, shape.size().width);
    let rows = spans(size.height, origin.y, content.height, shape.size().height);
    let stride = shape.size().width as usize;
    let mut result = vec![0.0; size.width as usize * size.height as usize];
    result
        .par_chunks_mut(size.width.max(1) as usize)
        .zip(rows)
        .for_each(|(target, rows)| {
            for (target, columns) in target.iter_mut().zip(&columns) {
                let sum: u32 = rows
                    .clone()
                    .flat_map(|row| &shape.values()[row * stride..][columns.clone()])
                    .map(|value| u32::from(*value))
                    .sum();
                *target = sum as f32 / (rows.len() * columns.len() * 255) as f32;
            }
        });
    result
}

fn apply_stroke(image: &mut PixelBuffer, stroke: &Stroke) {
    let size = image.size();
    let strength = f32::from(stroke.color.0[3]) / 255.0;
    cover(
        stroke,
        size,
        image.pixels_mut(),
        |pixel, coverage| match stroke.mode {
            StrokeMode::Erase => pixel[3] = scale_alpha(pixel[3], 1.0 - coverage * strength),
            StrokeMode::Paint => paint(pixel, stroke.color, coverage),
        },
    );
}

fn paint(pixel: &mut [u8; 4], color: Rgba8, coverage: f32) {
    let [r, g, b, a] = color.0;
    let top = coverage * f32::from(a) / 255.0;
    let bottom = f32::from(pixel[3]) / 255.0 * (1.0 - top);
    let alpha = top + bottom;
    if alpha > 0.0 {
        for (channel, paint) in pixel.iter_mut().zip([r, g, b]) {
            let mixed = f32::from(paint) * top + f32::from(*channel) * bottom;
            *channel = (mixed / alpha + 0.5) as u8;
        }
    }
    pixel[3] = (alpha * 255.0 + 0.5) as u8;
}

fn change_region(
    image: &mut PixelBuffer,
    region: &Region,
    area: PixelArea,
    change: impl Fn(&mut [u8; 4], f32) + Sync,
) {
    let width = image.size().width as usize;
    let coverage = RegionCoverage::new(region, area);
    image
        .pixels_mut()
        .par_chunks_mut(width)
        .enumerate()
        .skip(area.top as usize)
        .take(area.rows().len())
        .for_each(|(y, row)| {
            for (x, pixel) in area.columns().zip(&mut row[area.columns()]) {
                change(pixel, coverage.at(x, y));
            }
        });
}

fn obscure(
    image: &mut PixelBuffer,
    region: &Region,
    how: Obscure,
    area: PixelArea,
) -> Result<(), BufferError> {
    let (hidden, source) = match how {
        Obscure::Pixelate(side) => (pixelated(image, area, side)?, area),
        Obscure::Blur(deviation) => {
            let deviation = deviation.clamp(0.0, blur::MAX_DEVIATION);
            // What lies outside shines in, just as when the whole layer is blurred.
            let source = area
                .expanded(deviation * 3.0)
                .intersection(PixelArea::whole(image.size()));
            let mut copy = cropped(image, source)?;
            blur::blur(&mut copy, deviation)?;
            (copy, source)
        }
    };
    let (width, stride) = (image.size().width as usize, hidden.size().width as usize);
    let coverage = RegionCoverage::new(region, area);
    image
        .pixels_mut()
        .par_chunks_mut(width)
        .enumerate()
        .skip(area.top as usize)
        .take(area.rows().len())
        .for_each(|(y, row)| {
            let hidden = &hidden.pixels()[(y - source.top as usize) * stride..][..stride];
            for (x, pixel) in area.columns().zip(&mut row[area.columns()]) {
                let amount = coverage.at(x, y);
                let new = premultiply(hidden[x - source.left as usize]);
                let old = premultiply(*pixel);
                *pixel =
                    unpremultiply(std::array::from_fn(|c| old[c] + (new[c] - old[c]) * amount));
            }
        });
    Ok(())
}

/// The area as evenly colored squares.
fn pixelated(image: &PixelBuffer, area: PixelArea, side: f32) -> Result<PixelBuffer, BufferError> {
    let side = if side.is_finite() { side.max(1.0) } else { 1.0 };
    let mut result = cropped(image, area)?;
    let size = area.size();
    let width = size.width as usize;
    // Squares may have any size, so their edges are rounded one by one.
    let edges = |length: u32| {
        let count = (length as f32 / side).ceil() as usize;
        let edge =
            move |index: usize| ((index as f32 * side).round() as usize).min(length as usize);
        (0..count).map(move |index| edge(index)..edge(index + 1))
    };
    let mut rest = result.pixels_mut();
    let mut bands = Vec::new();
    for rows in edges(size.height) {
        let (band, remaining) = rest.split_at_mut(rows.len() * width);
        bands.push(band);
        rest = remaining;
    }
    bands.into_par_iter().for_each(|band| {
        for columns in edges(size.width) {
            let mut sum = [0.0; 4];
            for row in band.chunks(width) {
                for pixel in &row[columns.clone()] {
                    for (sum, channel) in sum.iter_mut().zip(premultiply(*pixel)) {
                        *sum += channel;
                    }
                }
            }
            let count = (columns.len() * band.len() / width).max(1) as f32;
            let average = unpremultiply(sum.map(|channel| channel / count));
            for row in band.chunks_mut(width) {
                row[columns.clone()].fill(average);
            }
        }
    });
    Ok(result)
}

/// A copy of an area, which may reach beyond the image, where it is transparent.
pub(crate) fn cropped(image: &PixelBuffer, area: PixelArea) -> Result<PixelBuffer, BufferError> {
    let mut result = PixelBuffer::filled(area.size(), Rgba8::default())?;
    let inside = area.intersection(PixelArea::whole(image.size()));
    if inside.is_empty() {
        return Ok(result);
    }
    let (stride, width) = (area.size().width as usize, image.size().width as usize);
    let target = inside.moved(-area.left, -area.top);
    result
        .pixels_mut()
        .par_chunks_mut(stride)
        .skip(target.top as usize)
        .zip(inside.rows())
        .for_each(|(row, y)| {
            row[target.columns()].copy_from_slice(&image.pixels()[y * width..][inside.columns()]);
        });
    Ok(result)
}

/// Calls `change` with how much of each touched pixel the stroke covers, from 0 to 1.
///
/// Every pixel is changed at most once, so overlapping parts of a stroke don't add up.
pub(crate) fn cover<T: Send>(
    stroke: &Stroke,
    size: Size,
    pixels: &mut [T],
    change: impl Fn(&mut T, f32) + Sync,
) {
    let area = stroke_bounds(stroke, size);
    if area.is_empty() {
        return;
    }
    let clip = stroke
        .clip
        .as_ref()
        .map(|clip| RegionCoverage::new(clip, area));
    let radius = (stroke.diameter / 2.0).max(0.5);
    // At least one pixel of falloff, or edges would look jagged.
    let falloff = (radius * (1.0 - stroke.hardness.clamp(0.0, 1.0))).max(1.0);
    let reach = radius + 0.5;
    let points: Vec<Point> = stroke
        .points
        .iter()
        .copied()
        .filter(|point| point.is_finite())
        .collect();
    let Some(&last) = points.last() else { return };
    let segments: Vec<(Point, Point)> = points
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .chain([(last, last)])
        .collect();

    let width = size.width as usize;
    pixels
        .par_chunks_mut(width)
        .enumerate()
        .skip(area.top as usize)
        .take(area.rows().len())
        .for_each_init(Vec::new, |distances, (row_index, row)| {
            let y = row_index as f32 + 0.5;
            distances.clear();
            for &(from, to) in &segments {
                if y < from.y.min(to.y) - reach || y > from.y.max(to.y) + reach {
                    continue;
                }
                if distances.is_empty() {
                    distances.resize(width, f32::INFINITY);
                }
                let start = (from.x.min(to.x) - reach).clamp(0.0, width as f32) as usize;
                let end = (from.x.max(to.x) + reach).clamp(0.0, width as f32).ceil() as usize;
                for (x, nearest) in (start..end).zip(&mut distances[start..end]) {
                    let distance = squared_distance(Point::new(x as f32 + 0.5, y), from, to);
                    *nearest = nearest.min(distance);
                }
            }
            if distances.is_empty() {
                return;
            }
            let near = area.columns().zip(&distances[area.columns()]);
            for (pixel, (x, &squared)) in row[area.columns()].iter_mut().zip(near) {
                let coverage = ((reach - squared.sqrt()) / falloff).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    // Easing in and out hides where a soft edge starts and ends.
                    let eased = if falloff > 1.0 {
                        coverage * coverage * (3.0 - 2.0 * coverage)
                    } else {
                        coverage
                    };
                    let allowed = clip.as_ref().map_or(1.0, |clip| clip.at(x, row_index));
                    if allowed > 0.0 {
                        change(pixel, eased * allowed);
                    }
                }
            }
        });
}

pub(crate) fn squared_distance(point: Point, from: Point, to: Point) -> f32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx * dx + dy * dy;
    let along = if length > 0.0 {
        (((point.x - from.x) * dx + (point.y - from.y) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (from.x + along * dx - point.x, from.y + along * dy - point.y);
    x * x + y * y
}

fn scale_alpha(alpha: u8, factor: f32) -> u8 {
    (f32::from(alpha) * factor + 0.5) as u8
}
