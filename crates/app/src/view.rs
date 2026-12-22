use pixels::{QuarterTurn, Size};

const MAX_SCALE: f32 = 64.0;
const MIN_DISPLAYED_SIDE: f32 = 16.0;

/// Position in the viewport, in physical pixels from its top left corner.
pub type Point = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    /// Follows the window size; never enlarges small images.
    Fit,
    /// Physical pixels per image pixel.
    Fixed(f32),
}

/// How the current image is placed in the window.
#[derive(Clone, Copy, Debug)]
pub struct View {
    image: Size,
    viewport: [f32; 2],
    /// Space to leave on every side when fitting.
    margin: f32,
    zoom: Zoom,
    /// Image center relative to the viewport center.
    offset: [f32; 2],
    turn: QuarterTurn,
    mirrored: bool,
}

/// Maps image pixels to viewport positions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub axis_x: [f32; 2],
    pub axis_y: [f32; 2],
    pub origin: Point,
}

impl View {
    pub fn new(image: Size, viewport: [f32; 2]) -> Self {
        Self {
            image,
            viewport,
            margin: 0.0,
            zoom: Zoom::Fit,
            offset: [0.0; 2],
            turn: QuarterTurn::None,
            mirrored: false,
        }
    }

    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    pub const fn image(&self) -> Size {
        self.image
    }

    pub fn set_viewport(&mut self, viewport: [f32; 2]) {
        self.viewport = viewport;
        self.clamp();
    }

    pub fn scale(&self) -> f32 {
        match self.zoom {
            Zoom::Fit => self.fit_scale(),
            Zoom::Fixed(scale) => scale,
        }
    }

    pub fn is_fit(&self) -> bool {
        self.zoom == Zoom::Fit
    }

    pub fn fit(&mut self) {
        self.zoom = Zoom::Fit;
        self.offset = [0.0; 2];
    }

    /// Changes the scale while keeping the image point under `anchor` in place.
    pub fn zoom_to(&mut self, scale: f32, anchor: Point) {
        let before = self.scale();
        let after = scale.clamp(self.min_scale(), MAX_SCALE.max(self.fit_scale()));
        let ratio = after / before;
        for axis in 0..2 {
            let anchor = anchor[axis] - self.viewport[axis] / 2.0;
            self.offset[axis] = anchor - (anchor - self.offset[axis]) * ratio;
        }
        self.zoom = Zoom::Fixed(after);
        self.clamp();
    }

    pub fn zoom_by(&mut self, factor: f32, anchor: Point) {
        self.zoom_to(self.scale() * factor, anchor);
    }

    /// Switches between fitting the window and one image pixel per screen pixel.
    pub fn toggle_actual_size(&mut self, anchor: Point) {
        if self.is_fit() && (self.scale() - 1.0).abs() > f32::EPSILON {
            self.zoom_to(1.0, anchor);
        } else {
            self.fit();
        }
    }

    pub fn pan(&mut self, delta: [f32; 2]) {
        self.offset = [self.offset[0] + delta[0], self.offset[1] + delta[1]];
        self.clamp();
    }

    pub fn can_pan(&self) -> bool {
        let displayed = self.displayed_size();
        // A fitted image can exceed the viewport by a rounding error.
        displayed[0] > self.viewport[0] + 0.5 || displayed[1] > self.viewport[1] + 0.5
    }

    pub fn center(&self) -> Point {
        self.viewport.map(|side| side / 2.0)
    }

    pub fn rotate_clockwise(&mut self) {
        self.turn = self.turn.clockwise();
        self.offset = [-self.offset[1], self.offset[0]];
        self.clamp();
    }

    pub fn rotate_counterclockwise(&mut self) {
        self.turn = self.turn.counterclockwise();
        self.offset = [self.offset[1], -self.offset[0]];
        self.clamp();
    }

    /// Mirrors what is on screen, whatever the rotation.
    pub fn flip_horizontally(&mut self) {
        self.mirrored = !self.mirrored;
        // The mirror applies before the turn, so a turned image needs the opposite turn.
        if self.turn.swaps_axes() {
            self.turn = self.turn.clockwise().clockwise();
        }
        self.offset[0] = -self.offset[0];
    }

    pub fn flip_vertically(&mut self) {
        self.flip_horizontally();
        self.turn = self.turn.clockwise().clockwise();
        self.offset = self.offset.map(|offset| -offset);
    }

    /// The change made to the image's orientation: mirror left to right, then turn.
    pub fn orientation(&self) -> (bool, QuarterTurn) {
        (self.mirrored, self.turn)
    }

    pub fn is_reoriented(&self) -> bool {
        self.mirrored || self.turn != QuarterTurn::None
    }

    pub fn placement(&self) -> Placement {
        let scale = self.scale();
        let mirror = if self.mirrored { -1.0 } else { 1.0 };
        let (axis_x, axis_y) = match self.turn {
            QuarterTurn::None => ([scale, 0.0], [0.0, scale]),
            QuarterTurn::Quarter => ([0.0, scale], [-scale, 0.0]),
            QuarterTurn::Half => ([-scale, 0.0], [0.0, -scale]),
            QuarterTurn::ThreeQuarters => ([0.0, -scale], [scale, 0.0]),
        };
        let axis_x = axis_x.map(|component| component * mirror);
        let half = [
            self.image.width as f32 / 2.0,
            self.image.height as f32 / 2.0,
        ];
        let displayed = self.displayed_size();
        let mut origin = [0.0; 2];
        for axis in 0..2 {
            // Snap the displayed corner to whole pixels, or 100% would look blurred.
            let corner = (self.viewport[axis] - displayed[axis]) / 2.0 + self.offset[axis];
            let center = corner.round() + displayed[axis] / 2.0;
            origin[axis] = center - axis_x[axis] * half[0] - axis_y[axis] * half[1];
        }
        Placement {
            axis_x,
            axis_y,
            origin,
        }
    }

    fn displayed_size(&self) -> [f32; 2] {
        let size = self.oriented_size();
        let scale = self.scale();
        [size.width as f32 * scale, size.height as f32 * scale]
    }

    fn oriented_size(&self) -> Size {
        if self.turn.swaps_axes() {
            self.image.transposed()
        } else {
            self.image
        }
    }

    fn fit_scale(&self) -> f32 {
        let size = self.oriented_size();
        let [width, height] = self
            .viewport
            .map(|side| (side - 2.0 * self.margin).max(1.0));
        (width / size.width as f32)
            .min(height / size.height as f32)
            .clamp(f32::MIN_POSITIVE, 1.0)
    }

    fn min_scale(&self) -> f32 {
        let longest = self.image.width.max(self.image.height) as f32;
        self.fit_scale().min(MIN_DISPLAYED_SIDE / longest)
    }

    /// Centers the image on axes where it fits and otherwise keeps it covering the viewport.
    fn clamp(&mut self) {
        let slack = |displayed: f32, viewport: f32| ((displayed - viewport) / 2.0).max(0.0);
        let [width, height] = self.displayed_size();
        let (x, y) = (
            slack(width, self.viewport[0]),
            slack(height, self.viewport[1]),
        );
        self.offset = [self.offset[0].clamp(-x, x), self.offset[1].clamp(-y, y)];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_screen(view: &View, [x, y]: Point) -> Point {
        let p = view.placement();
        [0, 1].map(|axis| p.origin[axis] + p.axis_x[axis] * x + p.axis_y[axis] * y)
    }

    fn assert_near(actual: Point, expected: Point) {
        for axis in 0..2 {
            assert!(
                (actual[axis] - expected[axis]).abs() <= 1.0,
                "{actual:?} should be near {expected:?}"
            );
        }
    }

    #[test]
    fn fit_shrinks_large_images_but_never_enlarges_small_ones() {
        assert_eq!(
            View::new(Size::new(2000, 500), [1000.0, 800.0]).scale(),
            0.5
        );
        assert_eq!(View::new(Size::new(20, 50), [1000.0, 800.0]).scale(), 1.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let mut view = View::new(Size::new(4000, 3000), [1000.0, 750.0]);
        let cursor = [700.0, 200.0];
        view.zoom_to(2.0, cursor);
        assert_near(to_screen(&view, [2800.0, 800.0]), cursor);
    }

    #[test]
    fn panning_stops_at_the_image_edge() {
        let mut view = View::new(Size::new(4000, 3000), [1000.0, 750.0]);
        view.zoom_to(1.0, view.center());
        view.pan([1e6, 1e6]);
        assert_near(to_screen(&view, [0.0, 0.0]), [0.0, 0.0]);
        view.pan([-1e6, -1e6]);
        assert_near(to_screen(&view, [4000.0, 3000.0]), [1000.0, 750.0]);
    }

    #[test]
    fn rotating_and_flipping_move_corners_as_seen_on_screen() {
        let mut view = View::new(Size::new(200, 100), [400.0, 400.0]);
        view.rotate_clockwise();
        assert_near(to_screen(&view, [0.0, 0.0]), [250.0, 100.0]);
        view.flip_horizontally();
        assert_near(to_screen(&view, [0.0, 0.0]), [150.0, 100.0]);
        view.flip_vertically();
        assert_near(to_screen(&view, [0.0, 0.0]), [150.0, 300.0]);
        view.flip_vertically();
        view.flip_horizontally();
        view.rotate_counterclockwise();
        assert!(!view.is_reoriented());
    }

    /// Saving a rotation uses the pixel operations, so they must match the preview.
    #[test]
    fn orientation_matches_the_pixel_operations() {
        let size = Size::new(3, 2);
        let data = (0..6).flat_map(|n| [n, 0, 0, 255]).collect();
        let image = pixels::PixelBuffer::from_rgba(size, data).unwrap();
        for steps in 0..8 {
            let mut view = View::new(size, [100.0, 100.0]);
            if steps >= 4 {
                view.flip_horizontally();
            }
            for _ in 0..steps % 4 {
                view.rotate_clockwise();
            }
            if steps % 3 == 0 {
                view.flip_vertically();
            }
            let (mirrored, turn) = view.orientation();
            let base = if mirrored {
                image.flipped_horizontally()
            } else {
                image.clone()
            };
            let saved = base.rotated(turn);
            let shown = view.oriented_size();
            assert_eq!(saved.size(), shown);
            let corner = [
                (100 - shown.width) as f32 / 2.0,
                (100 - shown.height) as f32 / 2.0,
            ]
            .map(f32::round);
            for y in 0..size.height {
                for x in 0..size.width {
                    let [sx, sy] = to_screen(&view, [x as f32 + 0.5, y as f32 + 0.5]);
                    let target = [sx - corner[0], sy - corner[1]].map(|v| v.floor() as u32);
                    assert_eq!(saved.get(target[0], target[1]), image.get(x, y), "{steps}");
                }
            }
        }
    }
}
