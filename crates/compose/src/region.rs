//! How much of each pixel belongs to a selected area.

use document::{Point, Region, RegionShape};
use pixels::Size;

use crate::{PixelArea, outline};

/// Coverage of a region within an area of the image, from 0 to 1.
pub(crate) enum RegionCoverage {
    Simple(SimpleRegion),
    Outlines {
        area: PixelArea,
        width: usize,
        coverage: Vec<f32>,
    },
}

impl RegionCoverage {
    pub fn new(region: &Region, area: PixelArea) -> Self {
        let RegionShape::Outlines(outlines) = &region.shape else {
            return Self::Simple(SimpleRegion::new(region));
        };
        let origin = Point::new(area.left as f32, area.top as f32);
        let size = area.size();
        Self::Outlines {
            area,
            width: size.width as usize,
            coverage: outline::coverage(&placed(outlines, region.corners, origin), size),
        }
    }

    /// `x` and `y` must lie in the area.
    pub fn at(&self, x: usize, y: usize) -> f32 {
        match self {
            Self::Simple(region) => region.at(Point::new(x as f32 + 0.5, y as f32 + 0.5)),
            Self::Outlines {
                area,
                width,
                coverage,
            } => coverage[(y - area.top as usize) * width + x - area.left as usize],
        }
    }
}

/// The pixels that a region can touch.
pub(crate) fn bounds(region: &Region, size: Size) -> PixelArea {
    PixelArea::around(region.corners)
        .expanded(1.0)
        .intersection(PixelArea::whole(size))
}

/// Outlines in the coordinates of the region's corners, relative to `start`.
fn placed(outlines: &[Vec<Point>], corners: [Point; 4], start: Point) -> Vec<Vec<Point>> {
    let [origin, right, _, bottom] = corners;
    let place = |point: &Point| {
        Point::new(
            origin.x - start.x + point.x * (right.x - origin.x) + point.y * (bottom.x - origin.x),
            origin.y - start.y + point.x * (right.y - origin.y) + point.y * (bottom.y - origin.y),
        )
    };
    outlines
        .iter()
        .map(|outline| outline.iter().map(place).collect())
        .collect()
}

/// A possibly slanted rectangle or ellipse.
pub(crate) struct SimpleRegion {
    is_ellipse: bool,
    origin: Point,
    /// Turn an offset from the origin into positions from 0 to 1 along both sides.
    along_width: Point,
    along_height: Point,
    width: f32,
    height: f32,
}

impl SimpleRegion {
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
