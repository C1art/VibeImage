use document::{Point, ShapeContent, ShapeKind};
use pixels::{BufferError, PixelBuffer, Rgba8};
use rayon::prelude::*;

use crate::{region::ellipse_depth, retouch::squared_distance};

pub(crate) fn draw(shape: &ShapeContent) -> Result<PixelBuffer, BufferError> {
    let Rgba8([r, g, b, a]) = shape.color;
    let mut image = PixelBuffer::filled(shape.size, Rgba8([r, g, b, 0]))?;
    let width = shape.size.width as usize;
    image
        .pixels_mut()
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, pixel) in row.iter_mut().enumerate() {
                let depth = depth(shape, Point::new(x as f32 + 0.5, y as f32 + 0.5));
                let coverage = (depth + 0.5).clamp(0.0, 1.0);
                pixel[3] = (f32::from(a) * coverage + 0.5) as u8;
            }
        });
    Ok(image)
}

/// How far a point is inside the shape; negative outside.
fn depth(shape: &ShapeContent, point: Point) -> f32 {
    let (width, height) = (shape.size.width as f32, shape.size.height as f32);
    let line_width = shape.stroke_width.unwrap_or(1.0).max(1.0);
    match shape.kind {
        ShapeKind::Rectangle => {
            let radius = shape.corner_radius.clamp(0.0, width.min(height) / 2.0);
            // How far into the corner's square, if at all.
            let x = radius - point.x.min(width - point.x);
            let y = radius - point.y.min(height - point.y);
            let to_edge = if x > 0.0 && y > 0.0 {
                radius - x.hypot(y)
            } else {
                radius - x.max(y)
            };
            outlined(to_edge, shape.stroke_width)
        }
        ShapeKind::Ellipse => {
            let to_edge = ellipse_depth(
                point.x - width / 2.0,
                point.y - height / 2.0,
                width / 2.0,
                height / 2.0,
            );
            outlined(to_edge, shape.stroke_width)
        }
        ShapeKind::Line => {
            let (start, end) = line_ends(shape, line_width / 2.0);
            line_width / 2.0 - squared_distance(point, start, end).sqrt()
        }
        ShapeKind::Arrow => arrow_depth(shape, point, line_width),
    }
}

/// Keeps outlines within the shape, so that they are never cut off at its edge.
fn outlined(to_edge: f32, stroke_width: Option<f32>) -> f32 {
    stroke_width.map_or(to_edge, |stroke| to_edge.min(stroke - to_edge))
}

fn line_ends(shape: &ShapeContent, margin: f32) -> (Point, Point) {
    let (width, height) = (shape.size.width as f32, shape.size.height as f32);
    let (x, y) = (margin.min(width / 2.0), margin.min(height / 2.0));
    (Point::new(x, y), Point::new(width - x, height - y))
}

fn arrow_depth(shape: &ShapeContent, point: Point, line_width: f32) -> f32 {
    let (start, tip) = line_ends(shape, line_width / 2.0);
    let length = start.distance(tip).max(1e-3);
    let (dx, dy) = ((tip.x - start.x) / length, (tip.y - start.y) / length);
    let head_length = (line_width * 4.0).min(length);
    let head_half_width = head_length * 0.5;

    // Position relative to the tip, measured backwards along the arrow and sideways.
    let (px, py) = (point.x - tip.x, point.y - tip.y);
    let back = -(px * dx + py * dy);
    let side = (px * dy - py * dx).abs();
    let slope = head_half_width / head_length;
    let head = ((back * slope - side) / slope.hypot(1.0)).min(head_length - back);

    let shaft_end = Point::new(tip.x - dx * head_length, tip.y - dy * head_length);
    let shaft = line_width / 2.0 - squared_distance(point, start, shaft_end).sqrt();
    head.max(shaft)
}
