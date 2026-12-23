//! Brush strokes on layers and masks.

use std::sync::Arc;

use document::{CopySource, CopyStroke, LayerContent, LayerId, Point, Retouch, Stroke, StrokeMode};
use egui::Pos2;
use pixels::Rgba8;

use super::{CloneSource, Editor, canvas::Drag, tool::Tool};
use crate::language::tr;

/// Closer points, in logical points, would only make strokes larger, not smoother.
const STROKE_STEP: f32 = 1.5;

/// A finished or growing brush movement, and where it belongs.
enum Mark {
    Mask(Arc<Stroke>),
    Retouch(Retouch),
}

impl Editor {
    /// `continues` draws a straight line from the end of the stroke before.
    pub(super) fn start_stroke(&mut self, pointer: Point, continues: bool) -> Option<Drag> {
        self.finish_edit();
        // Painting needs a layer; give the user one rather than nothing.
        let id = self
            .selected
            .filter(|id| self.document().layer(*id).is_some())
            .unwrap_or_else(|| self.add_layer_for_stroke());
        if let (Tool::Clone, Some(CloneSource::Place(place))) = (self.tool, self.clone_source) {
            let offset = Point::new(place.x - pointer.x, place.y - pointer.y);
            self.clone_source = Some(CloneSource::Offset(offset));
        }
        let start = self.stroke_end.filter(|_| continues);
        let points: Vec<Point> = start.into_iter().chain([pointer]).collect();
        let mark = self.mark_on_layer(&points)?;
        self.edit_stroke(id, |layer| match (mark, &mut layer.mask) {
            (Mark::Mask(stroke), Some(mask)) => mask.strokes.push(stroke),
            (Mark::Mask(_), None) => {}
            (Mark::Retouch(retouch), _) => layer.retouches.push(retouch),
        });
        Some(Drag::Stroke { points })
    }

    /// Becomes one step to undo together with the stroke.
    fn add_layer_for_stroke(&mut self) -> LayerId {
        let size = self.document().canvas();
        let id = self.edit_with_key(None, "stroke", |document| {
            document.add_layer(tr("Paint"), LayerContent::Paint(size))
        });
        self.selected = Some(id);
        self.paints_mask = false;
        id
    }

    fn edit_stroke(&mut self, id: LayerId, change: impl FnOnce(&mut document::Layer)) {
        self.edit_with_key(None, "stroke", |document| {
            if let Some(layer) = document.layer_mut(id) {
                change(layer);
            }
        });
    }

    /// Converts canvas positions into a stroke in the selected layer's own pixels.
    fn mark_on_layer(&self, points: &[Point]) -> Option<Mark> {
        let layer = self.selected_layer()?;
        let inverse = layer
            .transform
            .to_canvas(self.content_size(layer)?)
            .inverse()?;
        let Rgba8([r, g, b, a]) = self.settings.color;
        let alpha = (self.settings.brush_opacity * f32::from(a)).round() as u8;
        let paints_mask = self.paints_mask && layer.mask.is_some();
        let stroke = Stroke {
            mode: if self.tool == Tool::Eraser {
                StrokeMode::Erase
            } else {
                StrokeMode::Paint
            },
            points: points.iter().map(|point| inverse.apply(*point)).collect(),
            diameter: self.settings.brush_diameter * inverse.mean_scale(),
            hardness: self.settings.brush_hardness,
            color: if self.tool == Tool::Brush && !paints_mask {
                Rgba8([r, g, b, alpha])
            } else {
                // Only the strength counts.
                let strength = (self.settings.brush_opacity * 255.0).round() as u8;
                Rgba8([r, g, b, strength])
            },
            clip: self.selected_region(),
        };
        let source = match self.tool {
            Tool::Heal => CopySource::Matching,
            Tool::Clone => {
                let Some(CloneSource::Offset(offset)) = self.clone_source else {
                    return None;
                };
                // Only the direction and distance count, not the layer's position.
                let (from, to) = (inverse.apply(Point::default()), inverse.apply(offset));
                CopySource::Offset(Point::new(to.x - from.x, to.y - from.y))
            }
            _ if paints_mask => return Some(Mark::Mask(Arc::new(stroke))),
            _ => return Some(Mark::Retouch(Retouch::Stroke(Arc::new(stroke)))),
        };
        let copy = CopyStroke { stroke, source };
        Some(Mark::Retouch(Retouch::Copy(Arc::new(copy))))
    }

    pub(super) fn add_stroke_points(&mut self, positions: &[Pos2]) {
        let passed: Vec<Point> = positions.iter().map(|p| self.to_canvas(*p)).collect();
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if let Drag::Stroke { points } | Drag::Freeform { points, .. } = &mut drag {
            for point in passed {
                self.push_stroke_point(points, point);
            }
        }
        self.drag = Some(drag);
    }

    pub(super) fn push_stroke_point(&self, points: &mut Vec<Point>, point: Point) {
        let step = STROKE_STEP * self.canvas_per_point();
        if points
            .last()
            .is_none_or(|last| last.distance(point) >= step)
        {
            points.push(point);
        }
    }

    pub(super) fn extend_stroke(&mut self, points: &[Point]) {
        let (Some(id), Some(mark)) = (self.selected, self.mark_on_layer(points)) else {
            return;
        };
        self.edit_stroke(id, |layer| match mark {
            Mark::Mask(stroke) => {
                let strokes = layer.mask.as_mut().map(|mask| &mut mask.strokes);
                if let Some(last) = strokes.and_then(|strokes| strokes.last_mut()) {
                    *last = stroke;
                }
            }
            Mark::Retouch(retouch) => {
                if let Some(last) = layer.retouches.last_mut() {
                    *last = retouch;
                }
            }
        });
    }
}
