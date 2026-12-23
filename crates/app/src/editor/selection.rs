//! What is selected on the canvas, and turning it into other shapes.

use std::sync::Arc;

use document::{Point, RegionShape};
use pixels::Size;

use super::geometry::Area;

const ELLIPSE_STEPS: usize = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub area: Area,
    pub shape: RegionShape,
}

impl Selection {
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

    /// Closed outlines on the canvas.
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

    /// Everything on the canvas that isn't selected yet.
    pub fn inverted(&self, canvas: Size) -> Option<Self> {
        let mut outlines = self.outlines();
        outlines.push(Area::whole(canvas).corners().to_vec());
        Self::from_outlines(outlines)
    }
}
