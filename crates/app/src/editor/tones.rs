//! The levels and curves controls.

use crate::language::{key, tr};
use compose::Curve;
use document::{Curves, Layer, Levels, Point};
use egui::{Color32, Rect, Sense, Ui, Vec2};

use super::Editor;

const GRAPH_HEIGHT: f32 = 150.0;
const GRAB_DISTANCE: f32 = 12.0;

/// Brightness distribution of the composed image, each from 0 to 1.
pub type Histogram = [f32; 64];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    #[default]
    All,
    Red,
    Green,
    Blue,
}

impl Channel {
    const ALL: [(Self, &str, Color32); 4] = [
        (Self::All, key("All"), Color32::LIGHT_GRAY),
        (Self::Red, key("Red"), Color32::from_rgb(240, 80, 80)),
        (Self::Green, key("Green"), Color32::from_rgb(80, 200, 100)),
        (Self::Blue, key("Blue"), Color32::from_rgb(90, 140, 255)),
    ];

    fn points(self, curves: &mut Curves) -> &mut Vec<Point> {
        match self {
            Self::All => &mut curves.all,
            Self::Red => &mut curves.red,
            Self::Green => &mut curves.green,
            Self::Blue => &mut curves.blue,
        }
    }
}

pub fn histogram(image: &pixels::PixelBuffer) -> Histogram {
    // A sample is enough to draw it.
    let step = (image.pixels().len() / 100_000).max(1);
    let mut counts = [0_u32; 64];
    for [r, g, b, a] in image.pixels().iter().step_by(step) {
        if *a > 0 {
            let light = (u32::from(*r) * 2 + u32::from(*g) * 5 + u32::from(*b)) / 8;
            counts[light as usize / 4] += 1;
        }
    }
    let highest = counts.iter().copied().max().unwrap_or(0).max(1);
    // The root keeps one dominant color from flattening everything else.
    counts.map(|count| (count as f32 / highest as f32).sqrt())
}

impl Editor {
    pub(super) fn show_tones(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut levels = layer.levels;
        let slider =
            |ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, label: &str| {
                // Black and white start at zero, where a logarithm wouldn't work.
                let is_gamma = *range.start() >= 0.1;
                let slider = egui::Slider::new(value, range)
                    .logarithmic(is_gamma)
                    .fixed_decimals(2)
                    .text(label);
                let response = ui.add(slider);
                (
                    response.changed(),
                    response.drag_stopped() || response.lost_focus(),
                )
            };
        let results = [
            slider(ui, &mut levels.black, 0.0..=0.95, tr("Black")),
            slider(ui, &mut levels.gamma, 0.1..=10.0, tr("Middle")),
            slider(ui, &mut levels.white, 0.05..=1.0, tr("White")),
        ];
        if results.iter().any(|(changed, _)| *changed) {
            if levels.black > levels.white - 0.05 {
                // Whichever was moved pushes the other one along.
                if levels.black == layer.levels.black {
                    levels.black = levels.white - 0.05;
                } else {
                    levels.white = levels.black + 0.05;
                }
            }
            self.edit_continuously(id, "levels", |layer| layer.levels = levels);
        }
        if results.iter().any(|(_, done)| *done) {
            self.finish_edit();
        }

        ui.horizontal(|ui| {
            for (channel, name, _) in Channel::ALL {
                ui.selectable_value(&mut self.curve_channel, channel, tr(name));
            }
        });
        self.show_curve(ui, layer);
        let is_neutral = levels == Levels::default() && layer.curves == Curves::default();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!is_neutral, egui::Button::new(tr("Reset")))
                .clicked()
            {
                self.edit(|document| {
                    if let Some(layer) = document.layer_mut(id) {
                        layer.levels = Levels::default();
                        layer.curves = Curves::default();
                    }
                });
            }
            ui.weak(tr("Right-click removes a point"));
        });
    }

    fn show_curve(&mut self, ui: &mut Ui, layer: &Layer) {
        let size = Vec2::new(ui.available_width().min(236.0), GRAPH_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let channel = self.curve_channel;
        let mut curves = layer.curves.clone();
        let points = channel.points(&mut curves);
        if points.len() < 2 {
            *points = vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)];
        }
        let untouched = points.clone();
        let to_screen = |point: &Point| {
            egui::pos2(
                rect.left() + point.x * rect.width(),
                rect.bottom() - point.y * rect.height(),
            )
        };

        if let Some(pointer) = response.interact_pointer_pos() {
            let place = Point::new(
                ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
                ((rect.bottom() - pointer.y) / rect.height()).clamp(0.0, 1.0),
            );
            let grab_at = ui
                .input(|input| input.pointer.press_origin())
                .unwrap_or(pointer);
            let near = points
                .iter()
                .position(|point| to_screen(point).distance(grab_at) < GRAB_DISTANCE);
            if response.secondary_clicked() {
                if let Some(index) = near.filter(|_| points.len() > 2) {
                    points.remove(index);
                }
            } else if response.drag_started() || response.clicked() {
                self.curve_point = Some(near.unwrap_or_else(|| {
                    let index = points.partition_point(|point| point.x < place.x);
                    points.insert(index, place);
                    index
                }));
            }
            if response.dragged()
                && let Some(index) = self.curve_point
                && index < points.len()
            {
                // Points can't pass each other.
                let min = index.checked_sub(1).map_or(0.0, |i| points[i].x + 0.01);
                let max = points.get(index + 1).map_or(1.0, |next| next.x - 0.01);
                points[index] = Point::new(place.x.clamp(min, max.max(min)), place.y);
            }
        }
        if *points != untouched {
            let edited = curves.clone();
            self.edit_continuously(layer.id(), "curve", |layer| layer.curves = edited);
        }
        if response.drag_stopped() || response.clicked() || response.secondary_clicked() {
            self.curve_point = None;
            self.finish_edit();
        }
        self.paint_curve(ui, rect, &curves);
    }

    fn paint_curve(&self, ui: &Ui, rect: Rect, curves: &Curves) {
        let painter = ui.painter_at(rect.expand(6.0));
        let visuals = ui.visuals();
        painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
        if let Some(preview) = &self.preview {
            let width = rect.width() / preview.histogram.len() as f32;
            let color = visuals.weak_text_color().gamma_multiply(0.35);
            for (index, height) in preview.histogram.iter().enumerate() {
                let left = rect.left() + index as f32 * width;
                let bar = Rect::from_min_max(
                    egui::pos2(left, rect.bottom() - height * rect.height()),
                    egui::pos2(left + width, rect.bottom()),
                );
                painter.rect_filled(bar, 0.0, color);
            }
        }
        let grid = visuals.weak_text_color().gamma_multiply(0.3);
        painter.line_segment([rect.left_bottom(), rect.right_top()], (1.0, grid));
        for (channel, _, color) in Channel::ALL {
            let mut curves = curves.clone();
            let points = channel.points(&mut curves);
            let is_current = channel == self.curve_channel;
            if !is_current && points.is_empty() {
                continue;
            }
            let curve = Curve::new(points);
            let line = (0..=60)
                .map(|step| {
                    let x = step as f32 / 60.0;
                    rect.left_bottom() + Vec2::new(x * rect.width(), -curve.at(x) * rect.height())
                })
                .collect();
            let width = if is_current { 2.0 } else { 1.0 };
            painter.add(egui::Shape::line(line, (width, color)));
            if is_current {
                for point in points {
                    let position = rect.left_bottom()
                        + Vec2::new(point.x * rect.width(), -point.y * rect.height());
                    painter.circle(position, 4.5, Color32::WHITE, (1.5, Color32::BLACK));
                }
            }
        }
    }
}
