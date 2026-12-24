//! The levels and curves controls.

use crate::language::{key, tr};
use compose::Curve;
use document::{Curves, Layer, Levels, Point};
use egui::{Color32, Rect, Sense, Ui, Vec2};

use super::{
    Editor,
    properties::reset_button,
    widgets::{Change, SliderRow},
};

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

/// The darkest and brightest colors, leaving out a few stray pixels. From 0 to 1.
pub fn tonal_range(image: &pixels::PixelBuffer) -> (f32, f32) {
    // Colors are looked at separately, so that strong ones don't lose their details.
    let mut counts = [[0_usize; 256]; 3];
    for [colors @ .., alpha] in image.pixels() {
        if *alpha > 0 {
            for (counts, value) in counts.iter_mut().zip(colors) {
                counts[usize::from(*value)] += 1;
            }
        }
    }
    let ignored = counts[0].iter().sum::<usize>() / 200;
    let first_used = |levels: &mut dyn Iterator<Item = (usize, &usize)>| {
        let mut total = 0;
        for (level, count) in levels {
            total += count;
            if total > ignored {
                return Some(level as f32 / 255.0);
            }
        }
        None
    };
    let black = counts
        .iter()
        .filter_map(|counts| first_used(&mut counts.iter().enumerate()))
        .fold(1.0, f32::min);
    let white = counts
        .iter()
        .filter_map(|counts| first_used(&mut counts.iter().enumerate().rev()))
        .fold(0.0, f32::max);
    // Stretching an almost even color would only bring out noise.
    if white - black < 0.1 {
        (0.0, 1.0)
    } else {
        (black, white)
    }
}

impl Editor {
    pub(super) fn show_tones(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut levels = layer.levels;
        let row = |label, hint, min, max, default| SliderRow {
            label,
            hint,
            min,
            max,
            default,
            factor: 1.0,
            decimals: 2,
            suffix: "",
            logarithmic: None,
            neutral: default,
        };
        let hint = tr("Everything darker than this becomes black");
        let black = row(tr("Black"), hint, 0.0, 0.95, 0.0).show(ui, &mut levels.black);
        let hint = tr("Lighter or darker, but black and white stay");
        let mut middle = row(tr("Middle"), hint, 0.1, 10.0, 1.0);
        middle.logarithmic = Some(0.1);
        let middle = middle.show(ui, &mut levels.gamma);
        let hint = tr("Everything brighter than this becomes white");
        let white = row(tr("White"), hint, 0.05, 1.0, 1.0).show(ui, &mut levels.white);
        let change: Change = black.or(middle).or(white);
        if change.changed && levels.black > levels.white - 0.05 {
            // Whichever was moved pushes the other one along.
            if levels.black == layer.levels.black {
                levels.black = levels.white - 0.05;
            } else {
                levels.white = levels.black + 0.05;
            }
        }
        self.apply(change, id, "levels", |layer| layer.levels = levels);

        let names = Channel::ALL.map(|(_, name, _)| tr(name));
        let picked = Channel::ALL
            .iter()
            .position(|(channel, ..)| *channel == self.curve_channel);
        if let Some(index) = style::chips(ui, &names, picked) {
            self.curve_channel = Channel::ALL[index].0;
        }
        self.show_curve(ui, layer);
        let is_neutral = levels == Levels::default() && layer.curves == Curves::default();
        ui.horizontal(|ui| {
            let hint = tr("Makes the darkest color black and the brightest one white");
            if ui.button(tr("Auto")).on_hover_text(hint).clicked() {
                self.request_auto_levels(layer);
            }
            if reset_button(ui, !is_neutral) {
                self.edit_layer(id, |layer| {
                    layer.levels = Levels::default();
                    layer.curves = Curves::default();
                });
            }
        });
        ui.weak(tr("Drag the line to bend it. Right-click removes a point."));
    }

    fn show_curve(&mut self, ui: &mut Ui, layer: &Layer) {
        let size = Vec2::new(ui.available_width(), GRAPH_HEIGHT);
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
        if let Some(histogram) = &self.histogram {
            let width = rect.width() / histogram.len() as f32;
            let color = visuals.weak_text_color().gamma_multiply(0.35);
            for (index, height) in histogram.iter().enumerate() {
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

#[cfg(test)]
mod tests {
    use pixels::{PixelBuffer, Size};

    use super::*;

    #[test]
    fn stray_pixels_do_not_count_for_the_tonal_range() {
        let gray = |value: u8| [value, value, value, 255];
        let mut pixels: Vec<u8> = (0..1000)
            .flat_map(|index| gray(if index % 2 == 0 { 51 } else { 204 }))
            .collect();
        pixels[..4].copy_from_slice(&gray(0));
        pixels[4..8].copy_from_slice(&gray(255));
        let image = PixelBuffer::from_rgba(Size::new(100, 10), pixels).unwrap();
        assert_eq!(tonal_range(&image), (0.2, 0.8));
    }
}
