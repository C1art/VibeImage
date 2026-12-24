use std::f32::consts::{FRAC_PI_2, TAU};

use pixels::Size;
use serde::{Deserialize, Serialize};

/// Position in pixels; which space it belongs to depends on the context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlipAxis {
    Horizontal,
    Vertical,
}

/// The same angle between minus and plus half a turn.
pub fn normalized(radians: f32) -> f32 {
    let turns = radians / TAU;
    let result = (turns - turns.round()) * TAU;
    // Exact quarter turns keep images sharp.
    let quarters = result / FRAC_PI_2;
    if (quarters - quarters.round()).abs() < 1e-5 {
        quarters.round() * FRAC_PI_2
    } else {
        result
    }
}

/// Places a layer's content on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Where the center of the content goes on the canvas.
    pub center: Point,
    /// Negative values mirror.
    pub scale_x: f32,
    pub scale_y: f32,
    /// Clockwise, in radians.
    pub rotation: f32,
}

impl Transform {
    pub const fn at(center: Point) -> Self {
        Self {
            center,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
        }
    }

    /// Mirrors the layer in place, as seen on the canvas.
    pub fn flip(&mut self, axis: FlipAxis) {
        match axis {
            FlipAxis::Horizontal => self.scale_x = -self.scale_x,
            FlipAxis::Vertical => self.scale_y = -self.scale_y,
        }
        self.rotation = -self.rotation;
    }

    /// Turns the layer in place, clockwise.
    pub fn rotate(&mut self, radians: f32) {
        self.rotation = normalized(self.rotation + radians);
    }

    /// Maps content pixels to canvas pixels.
    pub fn to_canvas(self, content: Size) -> Affine {
        let (sin, cos) = self.rotation.sin_cos();
        let (a, b) = (cos * self.scale_x, sin * self.scale_x);
        let (c, d) = (-sin * self.scale_y, cos * self.scale_y);
        let (half_width, half_height) = (content.width as f32 / 2.0, content.height as f32 / 2.0);
        Affine {
            a,
            b,
            c,
            d,
            x: self.center.x - a * half_width - c * half_height,
            y: self.center.y - b * half_width - d * half_height,
        }
    }
}

/// `x' = a*x + c*y + x0`, `y' = b*x + d*y + y0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub x: f32,
    pub y: f32,
}

impl Affine {
    pub fn apply(self, point: Point) -> Point {
        Point::new(
            self.a * point.x + self.c * point.y + self.x,
            self.b * point.x + self.d * point.y + self.y,
        )
    }

    /// `None` when the content is squashed to nothing.
    pub fn inverse(self) -> Option<Self> {
        let determinant = self.a * self.d - self.b * self.c;
        if !determinant.is_finite() || determinant.abs() < 1e-9 {
            return None;
        }
        let (a, b) = (self.d / determinant, -self.b / determinant);
        let (c, d) = (-self.c / determinant, self.a / determinant);
        Some(Self {
            a,
            b,
            c,
            d,
            x: -(a * self.x + c * self.y),
            y: -(b * self.x + d * self.y),
        })
    }

    /// How far everything moves, if that is all that happens, and by whole pixels.
    pub fn whole_offset(self) -> Option<(i64, i64)> {
        // Over the largest images, a smaller error in scale doesn't add up to anything visible.
        let is_near = |value: f32, target: f32, tolerance: f32| (value - target).abs() < tolerance;
        let is_unscaled = is_near(self.a, 1.0, 1e-7)
            && is_near(self.d, 1.0, 1e-7)
            && is_near(self.b, 0.0, 1e-7)
            && is_near(self.c, 0.0, 1e-7);
        let (x, y) = (self.x.round(), self.y.round());
        let is_whole = is_near(self.x, x, 1e-3) && is_near(self.y, y, 1e-3);
        (is_unscaled && is_whole).then_some((x as i64, y as i64))
    }

    /// How much lengths grow on average.
    pub fn mean_scale(self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// Corners of the content on the canvas, clockwise from its top left.
    pub fn corners(self, content: Size) -> [Point; 4] {
        let (width, height) = (content.width as f32, content.height as f32);
        [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
            .map(|(x, y)| self.apply(Point::new(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_clockwise_around_the_center_and_invertible() {
        let transform = Transform {
            center: Point::new(50.0, 40.0),
            scale_x: 2.0,
            scale_y: -3.0,
            rotation: std::f32::consts::FRAC_PI_2,
        };
        let affine = transform.to_canvas(Size::new(10, 20));
        let center = affine.apply(Point::new(5.0, 10.0));
        assert!(center.distance(Point::new(50.0, 40.0)) < 1e-3);
        // One pixel to the right in the content is two pixels down on the canvas.
        let right = affine.apply(Point::new(6.0, 10.0));
        assert!(right.distance(Point::new(50.0, 42.0)) < 1e-3);

        let point = Point::new(3.0, 17.0);
        let back = affine.inverse().unwrap().apply(affine.apply(point));
        assert!(back.distance(point) < 1e-3);
    }
}
