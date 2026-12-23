use std::borrow::Cow;

use document::{Mask, Point, Region, RegionShape, Retouch, Stroke, StrokeMode};
use pixels::{PixelBuffer, Size};
use rayon::prelude::*;

use crate::{outline, repair};

pub(crate) fn apply(image: &mut PixelBuffer, retouch: &Retouch) {
    match retouch {
        Retouch::Stroke(stroke) => apply_stroke(image, stroke),
        Retouch::Clear(region) => apply_region(image, region, |coverage| 1.0 - coverage),
        Retouch::Keep(region) => apply_region(image, region, |coverage| coverage),
        Retouch::Copy(copy) => repair::apply(image, copy),
    }
}

/// `margin` is how far the content starts from the image's top left corner.
pub(crate) fn apply_mask(image: &mut PixelBuffer, mask: &Mask, margin: u32) {
    if !mask.enabled || (mask.strokes.is_empty() && !mask.starts_hidden) {
        return;
    }
    let start = if mask.starts_hidden { 0.0 } else { 1.0 };
    let mut visibility = vec![start; image.pixels().len()];
    for stroke in &mask.strokes {
        let target = match stroke.mode {
            StrokeMode::Paint => 1.0,
            StrokeMode::Erase => 0.0,
        };
        let shifted = shifted(stroke, margin as f32);
        cover(
            &shifted,
            image.size(),
            &mut visibility,
            |value, coverage| {
                *value += (target - *value) * coverage;
            },
        );
    }
    image
        .pixels_mut()
        .par_iter_mut()
        .zip(visibility)
        .for_each(|(pixel, visibility)| pixel[3] = scale_alpha(pixel[3], visibility));
}

fn shifted(stroke: &Stroke, distance: f32) -> Cow<'_, Stroke> {
    if distance == 0.0 {
        return Cow::Borrowed(stroke);
    }
    let mut stroke = stroke.clone();
    for point in &mut stroke.points {
        point.x += distance;
        point.y += distance;
    }
    Cow::Owned(stroke)
}

fn apply_stroke(image: &mut PixelBuffer, stroke: &Stroke) {
    let size = image.size();
    let [r, g, b, a] = stroke.color.0;
    let strength = f32::from(a) / 255.0;
    cover(
        stroke,
        size,
        image.pixels_mut(),
        |pixel, coverage| match stroke.mode {
            StrokeMode::Erase => pixel[3] = scale_alpha(pixel[3], 1.0 - coverage),
            StrokeMode::Paint => {
                let top = coverage * strength;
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
        },
    );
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
        .for_each_init(Vec::new, |distances, (y, row)| {
            let y = y as f32 + 0.5;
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
            for (pixel, &squared) in row.iter_mut().zip(&*distances) {
                let coverage = ((reach - squared.sqrt()) / falloff).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    // Easing in and out hides where a soft edge starts and ends.
                    let eased = if falloff > 1.0 {
                        coverage * coverage * (3.0 - 2.0 * coverage)
                    } else {
                        coverage
                    };
                    change(pixel, eased);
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

fn apply_region(image: &mut PixelBuffer, region: &Region, visibility: impl Fn(f32) -> f32 + Sync) {
    let width = image.size().width as usize;
    if let RegionShape::Outlines(outlines) = &region.shape {
        let coverage = outline::coverage(&placed(outlines, region.corners), image.size());
        image
            .pixels_mut()
            .par_iter_mut()
            .zip(coverage)
            .for_each(|(pixel, covered)| pixel[3] = scale_alpha(pixel[3], visibility(covered)));
        return;
    }
    let coverage = RegionCoverage::new(region);
    image
        .pixels_mut()
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate() {
                let covered = coverage.at(Point::new(x as f32 + 0.5, y as f32 + 0.5));
                pixel[3] = scale_alpha(pixel[3], visibility(covered));
            }
        });
}

/// Outlines in the coordinates of the region's corners.
fn placed(outlines: &[Vec<Point>], corners: [Point; 4]) -> Vec<Vec<Point>> {
    let [origin, right, _, bottom] = corners;
    let place = |point: &Point| {
        Point::new(
            origin.x + point.x * (right.x - origin.x) + point.y * (bottom.x - origin.x),
            origin.y + point.x * (right.y - origin.y) + point.y * (bottom.y - origin.y),
        )
    };
    outlines
        .iter()
        .map(|outline| outline.iter().map(place).collect())
        .collect()
}

struct RegionCoverage {
    is_ellipse: bool,
    origin: Point,
    /// Turn an offset from the origin into positions from 0 to 1 along both sides.
    along_width: Point,
    along_height: Point,
    width: f32,
    height: f32,
}

impl RegionCoverage {
    fn new(region: &Region) -> Self {
        let [origin, right, _, bottom] = region.corners;
        let (ux, uy) = (right.x - origin.x, right.y - origin.y);
        let (vx, vy) = (bottom.x - origin.x, bottom.y - origin.y);
        let determinant = ux * vy - uy * vx;
        let inverse = if determinant.abs() > 1e-6 {
            1.0 / determinant
        } else {
            0.0
        };
        Self {
            is_ellipse: region.shape == RegionShape::Ellipse,
            origin,
            along_width: Point::new(vy * inverse, -vx * inverse),
            along_height: Point::new(-uy * inverse, ux * inverse),
            width: ux.hypot(uy),
            height: vx.hypot(vy),
        }
    }

    fn at(&self, point: Point) -> f32 {
        if self.along_width == self.along_height {
            return 0.0;
        }
        let (dx, dy) = (point.x - self.origin.x, point.y - self.origin.y);
        let u = dx * self.along_width.x + dy * self.along_width.y;
        let v = dx * self.along_height.x + dy * self.along_height.y;
        let inside = if self.is_ellipse {
            ellipse_depth(
                (u - 0.5) * self.width,
                (v - 0.5) * self.height,
                self.width / 2.0,
                self.height / 2.0,
            )
        } else {
            let horizontal = u.min(1.0 - u) * self.width;
            let vertical = v.min(1.0 - v) * self.height;
            horizontal.min(vertical)
        };
        (inside + 0.5).clamp(0.0, 1.0)
    }
}

/// Approximate distance to the edge of an ellipse around the origin; negative outside.
pub(crate) fn ellipse_depth(x: f32, y: f32, radius_x: f32, radius_y: f32) -> f32 {
    let (nx, ny) = (x / radius_x, y / radius_y);
    let distance = nx.hypot(ny);
    if distance < 1e-6 {
        return radius_x.min(radius_y);
    }
    let gradient = (nx / radius_x).hypot(ny / radius_y) / distance;
    (1.0 - distance) / gradient
}

fn scale_alpha(alpha: u8, factor: f32) -> u8 {
    (f32::from(alpha) * factor + 0.5) as u8
}
