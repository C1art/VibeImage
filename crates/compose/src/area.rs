use document::Point;
use pixels::Size;

/// A rectangle of whole pixels. The right and bottom ends don't belong to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Keeps sums of positions far from overflowing, whatever damaged projects contain.
const LIMIT: f32 = 1e6;

impl PixelArea {
    pub const fn whole(size: Size) -> Self {
        Self {
            left: 0,
            top: 0,
            right: size.width as i32,
            bottom: size.height as i32,
        }
    }

    /// The smallest area that has all the points in it.
    pub fn around(points: impl IntoIterator<Item = Point>) -> Self {
        let mut area: Option<[f32; 4]> = None;
        for Point { x, y } in points.into_iter().filter(|point| point.is_finite()) {
            let [left, top, right, bottom] = area.get_or_insert([x, y, x, y]);
            (*left, *top) = (left.min(x), top.min(y));
            (*right, *bottom) = (right.max(x), bottom.max(y));
        }
        let [left, top, right, bottom] = area.unwrap_or_default();
        let limit = |value: f32| value.clamp(-LIMIT, LIMIT) as i32;
        Self {
            left: limit(left.floor()),
            top: limit(top.floor()),
            right: limit(right.ceil()),
            bottom: limit(bottom.ceil()),
        }
    }

    pub fn expanded(self, distance: f32) -> Self {
        let distance = distance.clamp(0.0, LIMIT).ceil() as i32;
        Self {
            left: self.left - distance,
            top: self.top - distance,
            right: self.right + distance,
            bottom: self.bottom + distance,
        }
    }

    pub fn intersection(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub const fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn contains(self, other: Self) -> bool {
        self.intersection(other) == other
    }

    pub fn size(self) -> Size {
        let side = |start: i32, end: i32| u32::try_from(end - start).unwrap_or(0);
        Size::new(side(self.left, self.right), side(self.top, self.bottom))
    }

    pub fn moved(self, x: i32, y: i32) -> Self {
        Self {
            left: self.left + x,
            top: self.top + y,
            right: self.right + x,
            bottom: self.bottom + y,
        }
    }

    pub(crate) fn columns(self) -> std::ops::Range<usize> {
        self.left as usize..self.right as usize
    }

    pub(crate) fn rows(self) -> std::ops::Range<usize> {
        self.top as usize..self.bottom as usize
    }
}
