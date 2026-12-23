//! What is selected on the canvas, and turning it into other shapes.

use std::sync::Arc;

use document::{Point, RegionShape};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use pixels::Size;

use super::geometry::Area;

const ELLIPSE_STEPS: usize = 180;

/// What a new selection does with the one before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Combine {
    #[default]
    Replace,
    Add,
    Subtract,
}

impl Combine {
    pub const fn from_modifiers(shift: bool, alt: bool) -> Self {
        match (shift, alt) {
            (_, true) => Self::Subtract,
            (true, false) => Self::Add,
            (false, false) => Self::Replace,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub area: Area,
    pub shape: RegionShape,
}

impl Selection {
    pub fn all(canvas: Size) -> Self {
        Self {
            area: Area::whole(canvas),
            shape: RegionShape::Rectangle,
        }
    }

    /// `outlines` are on the canvas. `None` if they enclose nothing.
    pub fn from_outlines(outlines: Vec<Vec<Point>>) -> Option<Self> {
        let points = || outlines.iter().flatten();
        let first = *points().next()?;
        let area = points().fold(Area::between(first, first), |area, point| Area {
            min: Point::new(area.min.x.min(point.x), area.min.y.min(point.y)),
            max: Point::new(area.max.x.max(point.x), area.max.y.max(point.y)),
        });
        if area.width() < 1.0 || area.height() < 1.0 {
            return None;
        }
        let relative = |point: Point| {
            Point::new(
                (point.x - area.min.x) / area.width(),
                (point.y - area.min.y) / area.height(),
            )
        };
        let outlines = outlines
            .into_iter()
            .map(|outline| outline.into_iter().map(relative).collect())
            .collect();
        Some(Self {
            area,
            shape: RegionShape::Outlines(Arc::new(outlines)),
        })
    }

    /// Closed outlines on the canvas. Where they overlap, there is a hole.
    pub fn outlines(&self) -> Vec<Vec<Point>> {
        let Area { min, .. } = self.area;
        let (width, height) = (self.area.width(), self.area.height());
        match &self.shape {
            RegionShape::Rectangle => vec![self.area.corners().to_vec()],
            RegionShape::Ellipse => {
                let center = self.area.center();
                let outline = (0..ELLIPSE_STEPS).map(|step| {
                    let angle = step as f32 / ELLIPSE_STEPS as f32 * std::f32::consts::TAU;
                    Point::new(
                        center.x + angle.cos() * width / 2.0,
                        center.y + angle.sin() * height / 2.0,
                    )
                });
                vec![outline.collect()]
            }
            RegionShape::Outlines(outlines) => outlines
                .iter()
                .map(|outline| {
                    let place = |p: &Point| Point::new(min.x + p.x * width, min.y + p.y * height);
                    outline.iter().map(place).collect()
                })
                .collect(),
        }
    }

    pub fn contains(&self, point: Point) -> bool {
        if !self.area.contains(point) {
            return false;
        }
        let is_left_of = |a: Point, b: Point| {
            (a.y <= point.y) != (b.y <= point.y)
                && a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x) > point.x
        };
        let crossings: usize = self
            .outlines()
            .iter()
            .map(|outline| {
                let next = outline.iter().cycle().skip(1);
                let edges = outline.iter().zip(next);
                edges.filter(|(a, b)| is_left_of(**a, **b)).count()
            })
            .sum();
        crossings % 2 == 1
    }

    /// `None` if nothing is left.
    pub fn combined(before: Option<Self>, new: Option<Self>, combine: Combine) -> Option<Self> {
        let rule = match combine {
            Combine::Replace => return new,
            Combine::Add => OverlayRule::Union,
            Combine::Subtract => OverlayRule::Difference,
        };
        let (Some(before), Some(new)) = (&before, &new) else {
            return match combine {
                Combine::Subtract => before,
                _ => before.or(new),
            };
        };
        let points = |selection: &Self| -> Vec<Vec<[f32; 2]>> {
            let outlines = selection.outlines();
            outlines
                .into_iter()
                .map(|outline| outline.into_iter().map(|p| [p.x, p.y]).collect())
                .collect()
        };
        let shapes = points(before).overlay(&points(new), rule, FillRule::EvenOdd);
        let outlines = shapes
            .into_iter()
            .flatten()
            .map(|outline| outline.into_iter().map(|[x, y]| Point::new(x, y)).collect())
            .collect();
        Self::from_outlines(outlines)
    }

    pub fn moved(&self, dx: f32, dy: f32) -> Self {
        let mut moved = self.clone();
        for corner in [&mut moved.area.min, &mut moved.area.max] {
            corner.x += dx;
            corner.y += dy;
        }
        moved
    }

    /// Everything on the canvas that isn't selected yet.
    pub fn inverted(&self, canvas: Size) -> Option<Self> {
        let all = Some(Self::all(canvas));
        Self::combined(all, Some(self.clone()), Combine::Subtract)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(left: f32, top: f32, right: f32, bottom: f32) -> Selection {
        Selection {
            area: Area::between(Point::new(left, top), Point::new(right, bottom)),
            shape: RegionShape::Rectangle,
        }
    }

    #[test]
    fn selections_can_be_joined_cut_and_inverted() {
        let (a, b) = (
            rectangle(10.0, 10.0, 30.0, 30.0),
            rectangle(20.0, 20.0, 50.0, 40.0),
        );
        let both = Selection::combined(Some(a.clone()), Some(b.clone()), Combine::Add).unwrap();
        assert_eq!(both.area, rectangle(10.0, 10.0, 50.0, 40.0).area);
        // The overlap must not become a hole.
        for (x, y, expected) in [(25.0, 25.0, true), (45.0, 35.0, true), (45.0, 15.0, false)] {
            assert_eq!(both.contains(Point::new(x, y)), expected, "{x},{y}");
        }
        let rest = Selection::combined(Some(a.clone()), Some(b), Combine::Subtract).unwrap();
        assert!(rest.contains(Point::new(15.0, 15.0)));
        assert!(!rest.contains(Point::new(25.0, 25.0)));
        assert_eq!(
            Selection::combined(Some(a.clone()), Some(a.clone()), Combine::Subtract),
            None
        );

        let canvas = Size::new(60, 60);
        let outside = a.inverted(canvas).unwrap();
        assert!(outside.contains(Point::new(5.0, 5.0)));
        assert!(!outside.contains(Point::new(15.0, 15.0)));
        assert_eq!(Selection::all(canvas).inverted(canvas), None);
    }
}
