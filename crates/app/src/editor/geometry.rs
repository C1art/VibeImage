//! Positions and hit tests on the canvas, independent of how things are drawn.

use document::{Affine, Layer, Point, Region, RegionShape, Transform};
use pixels::Size;

/// Axis-aligned area on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub min: Point,
    pub max: Point,
}

impl Area {
    pub fn between(a: Point, b: Point) -> Self {
        Self {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    pub fn whole(canvas: Size) -> Self {
        Self::between(
            Point::default(),
            Point::new(canvas.width as f32, canvas.height as f32),
        )
    }

    /// The largest centered area with the given proportions that stays free of empty corners when
    /// the canvas content is turned around its center.
    pub fn within_turned(canvas: Size, radians: f32, aspect: f32) -> Self {
        let (sin, cos) = (radians.sin().abs(), radians.cos().abs());
        let whole = Self::whole(canvas);
        let height =
            (whole.width() / (aspect * cos + sin)).min(whole.height() / (aspect * sin + cos));
        let half = Point::new(height * aspect / 2.0, height / 2.0);
        let center = whole.center();
        Self {
            min: Point::new(center.x - half.x, center.y - half.y),
            max: Point::new(center.x + half.x, center.y + half.y),
        }
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn center(&self) -> Point {
        Point::new(
            (self.min.x + self.max.x) / 2.0,
            (self.min.y + self.max.y) / 2.0,
        )
    }

    /// Whole pixels within the canvas, or `None` if nothing is left.
    pub fn snapped(&self, canvas: Size) -> Option<Self> {
        let clamp = |value: f32, side: u32| value.round().clamp(0.0, side as f32);
        let area = Self {
            min: Point::new(
                clamp(self.min.x, canvas.width),
                clamp(self.min.y, canvas.height),
            ),
            max: Point::new(
                clamp(self.max.x, canvas.width),
                clamp(self.max.y, canvas.height),
            ),
        };
        (area.width() >= 1.0 && area.height() >= 1.0).then_some(area)
    }

    pub fn size(&self) -> Size {
        Size::new(self.width().round() as u32, self.height().round() as u32)
    }

    pub fn contains(&self, point: Point) -> bool {
        (self.min.x..self.max.x).contains(&point.x) && (self.min.y..self.max.y).contains(&point.y)
    }

    pub fn corners(&self) -> [Point; 4] {
        [
            self.min,
            Point::new(self.max.x, self.min.y),
            self.max,
            Point::new(self.min.x, self.max.y),
        ]
    }

    /// The same area as seen from a layer's own pixels.
    pub fn on_layer(&self, layer: &Layer, content: Size, shape: RegionShape) -> Option<Region> {
        let inverse = layer.transform.to_canvas(content).inverse()?;
        Some(Region {
            shape,
            corners: self.corners().map(|corner| inverse.apply(corner)),
        })
    }
}

/// The area after dragging one of its edges or corners to `pointer`, all within the canvas.
///
/// `handle` is the position on the outline, from -1 to 1 on both axes.
pub fn resize_area(
    start: Area,
    handle: (f32, f32),
    pointer: Point,
    aspect: Option<f32>,
    canvas: Size,
) -> Area {
    let whole = Area::whole(canvas);
    let pointer = Point::new(
        pointer.x.clamp(whole.min.x, whole.max.x),
        pointer.y.clamp(whole.min.y, whole.max.y),
    );
    let (x, y) = handle;
    let anchor = Point::new(
        if x < 0.0 { start.max.x } else { start.min.x },
        if y < 0.0 { start.max.y } else { start.min.y },
    );
    if x != 0.0 && y != 0.0 {
        return corner_area(anchor, pointer, aspect, canvas);
    }
    let (min, max) = (start.min, start.max);
    let dragged = if x == 0.0 {
        Area::between(Point::new(min.x, anchor.y), Point::new(max.x, pointer.y))
    } else {
        Area::between(Point::new(anchor.x, min.y), Point::new(pointer.x, max.y))
    };
    let Some(aspect) = aspect else {
        return dragged;
    };
    // The other side grows and shrinks evenly around its middle.
    let center = start.center();
    let room = |center: f32, side: u32| center.min(side as f32 - center) * 2.0;
    if x == 0.0 {
        let width = (dragged.height() * aspect).min(room(center.x, canvas.width));
        let end = anchor.y + (width / aspect).copysign(pointer.y - anchor.y);
        Area::between(
            Point::new(center.x - width / 2.0, anchor.y),
            Point::new(center.x + width / 2.0, end),
        )
    } else {
        let height = (dragged.width() / aspect).min(room(center.y, canvas.height));
        let end = anchor.x + (height * aspect).copysign(pointer.x - anchor.x);
        Area::between(
            Point::new(anchor.x, center.y - height / 2.0),
            Point::new(end, center.y + height / 2.0),
        )
    }
}

/// Like [`area_with_aspect`], but stays within the canvas without losing its proportions.
fn corner_area(anchor: Point, pointer: Point, aspect: Option<f32>, canvas: Size) -> Area {
    let area = area_with_aspect(anchor, pointer, aspect);
    let room = |anchor: f32, pointer: f32, side: u32| {
        if pointer < anchor {
            anchor
        } else {
            side as f32 - anchor
        }
    };
    let fit = (room(anchor.x, pointer.x, canvas.width) / area.width().max(1e-3))
        .min(room(anchor.y, pointer.y, canvas.height) / area.height().max(1e-3))
        .min(1.0);
    let (width, height) = (area.width() * fit, area.height() * fit);
    Area::between(
        anchor,
        Point::new(
            anchor.x + width.copysign(pointer.x - anchor.x),
            anchor.y + height.copysign(pointer.y - anchor.y),
        ),
    )
}

/// `anchor` stays put while the opposite corner follows `pointer`.
pub fn area_with_aspect(anchor: Point, pointer: Point, aspect: Option<f32>) -> Area {
    let Some(aspect) = aspect else {
        return Area::between(anchor, pointer);
    };
    let (dx, dy) = (pointer.x - anchor.x, pointer.y - anchor.y);
    let width = dx.abs().max(dy.abs() * aspect);
    Area::between(
        anchor,
        Point::new(
            anchor.x + width.copysign(dx),
            anchor.y + (width / aspect).copysign(dy),
        ),
    )
}

/// Something on the selected layer that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    /// Position on the content's outline, from -1 to 1 on both axes.
    Scale {
        x: f32,
        y: f32,
    },
    Rotate,
}

pub const SCALE_HANDLES: [(f32, f32); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
];

/// Where a handle is on the canvas. `rotate_distance` is in canvas pixels.
pub fn handle_position(
    transform: Transform,
    content: Size,
    handle: Handle,
    rotate_distance: f32,
) -> Point {
    let (half_width, half_height) = (content.width as f32 / 2.0, content.height as f32 / 2.0);
    let (x, y) = match handle {
        Handle::Scale { x, y } => (
            x * half_width * transform.scale_x,
            y * half_height * transform.scale_y,
        ),
        // Above the layer as the user sees it, even if it is mirrored.
        Handle::Rotate => (
            0.0,
            -half_height * transform.scale_y.abs() - rotate_distance,
        ),
    };
    let (sin, cos) = transform.rotation.sin_cos();
    Point::new(
        transform.center.x + x * cos - y * sin,
        transform.center.y + x * sin + y * cos,
    )
}

/// The transform after dragging a handle to `pointer`, starting from `start`.
pub fn drag_handle(
    start: Transform,
    content: Size,
    handle: Handle,
    pointer: Point,
    keep_proportions: bool,
    snap_angle: bool,
) -> Transform {
    let mut result = start;
    match handle {
        Handle::Rotate => {
            let angle = (pointer.y - start.center.y).atan2(pointer.x - start.center.x)
                + std::f32::consts::FRAC_PI_2;
            let step = std::f32::consts::PI / 12.0;
            result.rotation = if snap_angle {
                (angle / step).round() * step
            } else {
                angle
            };
        }
        Handle::Scale { x, y } => {
            // The opposite side of the layer stays where it is.
            let anchor = handle_position(start, content, Handle::Scale { x: -x, y: -y }, 0.0);
            let (sin, cos) = start.rotation.sin_cos();
            let (dx, dy) = (pointer.x - anchor.x, pointer.y - anchor.y);
            let (along, down) = (dx * cos + dy * sin, -dx * sin + dy * cos);
            let mut scale_x = if x == 0.0 {
                start.scale_x
            } else {
                along / (x * content.width as f32)
            };
            let mut scale_y = if y == 0.0 {
                start.scale_y
            } else {
                down / (y * content.height as f32)
            };
            if keep_proportions && x != 0.0 && y != 0.0 {
                let factor = ((scale_x / start.scale_x) + (scale_y / start.scale_y)) / 2.0;
                scale_x = start.scale_x * factor;
                scale_y = start.scale_y * factor;
            }
            result.scale_x = at_least_one_pixel(scale_x, content.width);
            result.scale_y = at_least_one_pixel(scale_y, content.height);
            let moved = handle_position(result, content, Handle::Scale { x: -x, y: -y }, 0.0);
            result.center.x += anchor.x - moved.x;
            result.center.y += anchor.y - moved.y;
        }
    }
    result
}

fn at_least_one_pixel(scale: f32, side: u32) -> f32 {
    let smallest = 1.0 / side as f32;
    if scale.abs() < smallest {
        smallest.copysign(scale)
    } else {
        scale
    }
}

pub fn contains(to_canvas: Affine, content: Size, point: Point) -> bool {
    to_canvas.inverse().is_some_and(|inverse| {
        let inside = inverse.apply(point);
        (0.0..content.width as f32).contains(&inside.x)
            && (0.0..content.height as f32).contains(&inside.y)
    })
}

/// The smallest area that covers a layer.
pub fn bounds(transform: Transform, content: Size) -> Area {
    let corners = transform.to_canvas(content).corners(content);
    let [first, ..] = corners;
    corners
        .into_iter()
        .fold(Area::between(first, first), |area, corner| Area {
            min: Point::new(area.min.x.min(corner.x), area.min.y.min(corner.y)),
            max: Point::new(area.max.x.max(corner.x), area.max.y.max(corner.y)),
        })
}

/// Shifts a layer so that its edges or center line up with those of the canvas or other layers.
///
/// Returns the center to use, and the canvas positions it snapped to.
pub fn snap(
    transform: Transform,
    content: Size,
    targets: &[Area],
    tolerance: f32,
) -> (Point, Option<f32>, Option<f32>) {
    let own = bounds(transform, content);
    let axis = |center: f32, own: (f32, f32), range: fn(&Area) -> (f32, f32)| {
        let (min, max) = own;
        targets
            .iter()
            .flat_map(|target| {
                let (start, end) = range(target);
                [start, (start + end) / 2.0, end]
            })
            .flat_map(|line| [min, center, max].map(|value| (line, line - value)))
            .filter(|(_, distance)| distance.abs() <= tolerance)
            .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
    };
    let columns = |area: &Area| (area.min.x, area.max.x);
    let rows = |area: &Area| (area.min.y, area.max.y);
    let x = axis(transform.center.x, columns(&own), columns);
    let y = axis(transform.center.y, rows(&own), rows);
    let center = Point::new(
        transform.center.x + x.map_or(0.0, |(_, distance)| distance),
        transform.center.y + y.map_or(0.0, |(_, distance)| distance),
    );
    (center, x.map(|(line, _)| line), y.map(|(line, _)| line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straightening_leaves_no_empty_corners_and_wastes_nothing() {
        let canvas = Size::new(1200, 800);
        for (degrees, aspect) in [(0.0_f32, 1.5), (7.0, 1.5), (-30.0, 1.0), (45.0, 0.5)] {
            let angle = degrees.to_radians();
            let area = Area::within_turned(canvas, angle, aspect);
            assert!((area.width() / area.height() - aspect).abs() < 1e-3);
            // Turned back, every corner has to be on the canvas, and one on its edge.
            let distances = area.corners().map(|corner| {
                let (x, y) = (corner.x - 600.0, corner.y - 400.0);
                let u = x * angle.cos() + y * angle.sin();
                let v = y * angle.cos() - x * angle.sin();
                (600.0 - u.abs()).min(400.0 - v.abs())
            });
            let closest = distances.into_iter().fold(f32::INFINITY, f32::min);
            assert!(closest.abs() < 0.01, "{degrees}: {closest}");
        }
    }

    const CONTENT: Size = Size::new(100, 50);

    fn rotated() -> Transform {
        Transform {
            center: Point::new(200.0, 150.0),
            scale_x: 1.5,
            scale_y: -0.5,
            rotation: 0.6,
        }
    }

    #[test]
    fn scaling_keeps_the_opposite_corner_and_follows_the_pointer() {
        for (x, y) in SCALE_HANDLES {
            let handle = Handle::Scale { x, y };
            let opposite = Handle::Scale { x: -x, y: -y };
            let grabbed = handle_position(rotated(), CONTENT, handle, 0.0);
            let pointer = Point::new(grabbed.x + 13.0, grabbed.y - 7.0);
            let after = drag_handle(rotated(), CONTENT, handle, pointer, false, false);
            let fixed = handle_position(rotated(), CONTENT, opposite, 0.0);
            let still = handle_position(after, CONTENT, opposite, 0.0);
            assert!(fixed.distance(still) < 0.01, "{handle:?}");
            if x != 0.0 && y != 0.0 {
                let moved = handle_position(after, CONTENT, handle, 0.0);
                assert!(moved.distance(pointer) < 0.01, "{handle:?}");
            }
        }
    }

    #[test]
    fn grabbing_a_handle_without_moving_changes_nothing() {
        for handle in [Handle::Rotate, Handle::Scale { x: 1.0, y: 1.0 }] {
            let grabbed = handle_position(rotated(), CONTENT, handle, 20.0);
            let after = drag_handle(rotated(), CONTENT, handle, grabbed, true, false);
            assert!((after.rotation - rotated().rotation).abs() < 1e-3);
            assert!((after.scale_x - rotated().scale_x).abs() < 1e-3);
        }
    }

    #[test]
    fn snapping_picks_the_nearest_line() {
        let canvas = [Area::whole(Size::new(400, 300))];
        let near_left = Transform::at(Point::new(53.0, 100.0));
        let (center, x, y) = snap(near_left, CONTENT, &canvas, 5.0);
        assert_eq!((center, x, y), (Point::new(50.0, 100.0), Some(0.0), None));
        let near_middle = Transform::at(Point::new(203.0, 148.0));
        let (center, x, y) = snap(near_middle, CONTENT, &canvas, 5.0);
        assert_eq!(center, Point::new(200.0, 150.0));
        assert_eq!((x, y), (Some(200.0), Some(150.0)));
    }

    #[test]
    fn aspect_keeps_the_anchor_corner() {
        let area = area_with_aspect(Point::new(50.0, 50.0), Point::new(10.0, 45.0), Some(2.0));
        assert_eq!(area.max, Point::new(50.0, 50.0));
        assert_eq!((area.width(), area.height()), (40.0, 20.0));
    }

    #[test]
    fn resizing_an_area_keeps_its_proportions_at_the_edge_of_the_canvas() {
        let canvas = Size::new(400, 300);
        let start = Area::between(Point::new(100.0, 100.0), Point::new(200.0, 200.0));
        let far = Point::new(900.0, 900.0);
        let resize = |handle, aspect| resize_area(start, handle, far, aspect, canvas);

        let edge = resize((1.0, 0.0), None);
        assert_eq!((edge.min, edge.max), (start.min, Point::new(400.0, 200.0)));
        let corner = resize((1.0, 1.0), Some(1.0));
        assert_eq!(
            (corner.min, corner.size()),
            (start.min, Size::new(200, 200))
        );
        // The middle of the other sides stays where it is.
        let square = resize((1.0, 0.0), Some(1.0));
        assert_eq!(square.size(), Size::new(300, 300));
        assert_eq!((square.min.x, square.center().y), (100.0, 150.0));
        let top = resize_area(start, (0.0, -1.0), Point::new(0.0, 50.0), Some(1.0), canvas);
        assert_eq!((top.max.y, top.center().x), (200.0, 150.0));
        assert_eq!(top.size(), Size::new(150, 150));
    }
}
