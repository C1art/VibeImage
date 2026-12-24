//! Small controls that the editor's bars and panels are made of.

use egui::{Response, Ui, Vec2};

use crate::language::tr;

const LABEL_WIDTH: f32 = 86.0;
const VALUE_WIDTH: f32 = 54.0;
pub const ROW_HEIGHT: f32 = 26.0;
const BUTTON: f32 = 32.0;

/// What happened to a control in this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub changed: bool,
    /// The user let go of it, so the next change is a new step to undo.
    pub done: bool,
}

impl Change {
    pub fn of(response: &Response) -> Self {
        Self {
            changed: response.changed(),
            done: response.drag_stopped() || response.clicked() || response.lost_focus(),
        }
    }

    pub fn once(changed: bool) -> Self {
        Self {
            changed,
            done: changed,
        }
    }

    pub fn or(self, other: Self) -> Self {
        Self {
            changed: self.changed || other.changed,
            done: self.done || other.done,
        }
    }
}

/// A slider with its name in front and its value behind it, all in line with the others.
#[derive(Clone, Copy, Debug)]
pub struct SliderRow<'a> {
    pub label: &'a str,
    pub hint: &'a str,
    pub min: f32,
    pub max: f32,
    /// What a double-click brings back.
    pub default: f32,
    /// How the value is shown: multiplied by this, with these decimals and suffix.
    pub factor: f32,
    pub decimals: usize,
    pub suffix: &'a str,
    /// Finer steps for small values. The smaller the number, the finer they are.
    pub logarithmic: Option<f32>,
    /// Where nothing changes, for values that go both ways.
    pub neutral: f32,
}

impl<'a> SliderRow<'a> {
    pub fn percent(label: &'a str, hint: &'a str, min: f32, default: f32) -> Self {
        Self {
            label,
            hint,
            min,
            max: 1.0,
            default,
            factor: 100.0,
            decimals: 0,
            suffix: "%",
            logarithmic: None,
            neutral: 0.0,
        }
    }

    pub fn length(label: &'a str, hint: &'a str, max: f32, default: f32) -> Self {
        Self {
            label,
            hint,
            min: 0.0,
            max,
            default,
            factor: 1.0,
            decimals: 1,
            suffix: "",
            logarithmic: Some(0.5),
            neutral: 0.0,
        }
    }

    pub fn show(self, ui: &mut Ui, value: &mut f32) -> Change {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let width = ui.available_width();
            row_label(ui, self.label);
            self.controls(ui, value, width - LABEL_WIDTH - VALUE_WIDTH - 12.0)
        })
        .inner
    }

    /// As compact as possible, for the bar above the canvas.
    pub fn show_in_bar(self, ui: &mut Ui, value: &mut f32) -> Change {
        ui.add_space(4.0);
        ui.label(self.label).on_hover_text(self.hint);
        self.controls(ui, value, 100.0)
    }

    /// The place on the slider, from 0 to 1.
    fn fraction(self, value: f32) -> f32 {
        let (min, max) = (self.min, self.max);
        let value = value.clamp(min, max);
        match self.logarithmic {
            Some(_) if min > 0.0 => (value / min).ln() / (max / min).ln(),
            Some(step) => ((value - min) / step).ln_1p() / ((max - min) / step).ln_1p(),
            None => (value - min) / (max - min),
        }
    }

    /// The opposite, rounded to what is shown.
    fn value_at(self, fraction: f32) -> f32 {
        let (min, max) = (self.min, self.max);
        let value = match self.logarithmic {
            Some(_) if min > 0.0 => min * (max / min).powf(fraction),
            Some(step) => min + step * (fraction * ((max - min) / step).ln_1p()).exp_m1(),
            None => min + (max - min) * fraction,
        };
        let steps = self.factor * 10_f32.powi(self.decimals as i32);
        ((value * steps).round() / steps).clamp(min, max)
    }

    fn controls(self, ui: &mut Ui, value: &mut f32, width: f32) -> Change {
        let (min, max) = (self.min * self.factor, self.max * self.factor);
        let mut shown = *value * self.factor;
        let mut fraction = self.fraction(*value);
        let neutral = self.fraction(self.neutral);
        let slider = style::slider(ui, &mut fraction, neutral, width);
        if slider.changed() {
            shown = self.value_at(fraction) * self.factor;
        }
        let reset = tr("Double-click to reset");
        let hint = if self.hint.is_empty() {
            reset.to_owned()
        } else {
            format!("{}\n{reset}", self.hint)
        };
        let slider = slider.on_hover_text(hint);
        let is_double_click = ui.input(|input| {
            input
                .pointer
                .button_double_clicked(egui::PointerButton::Primary)
        });
        let number = egui::DragValue::new(&mut shown)
            .range(min..=max)
            // Showing a layer must never change it.
            .clamp_existing_to_range(false)
            .speed((max - min) / 300.0)
            .fixed_decimals(self.decimals)
            .suffix(self.suffix);
        let number = ui
            .add_sized([VALUE_WIDTH, ROW_HEIGHT], number)
            .on_hover_text(tr("Click to type a number"));
        let mut change = Change::of(&slider).or(Change::of(&number));
        if slider.contains_pointer() && is_double_click {
            shown = self.default * self.factor;
            change = Change::once(true);
        }
        if change.changed {
            *value = shown / self.factor;
        }
        change
    }
}

/// The name of a setting, always equally wide.
pub fn row_label(ui: &mut Ui, text: &str) {
    let size = Vec2::new(LABEL_WIDTH, ROW_HEIGHT);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.add(egui::Label::new(text).truncate().selectable(false));
        },
    );
}

pub fn icon_button(ui: &mut Ui, icon: &str, hint: &str) -> bool {
    style::icon_button(ui, icon, BUTTON, hint).clicked()
}

pub fn enabled_icon_button(ui: &mut Ui, enabled: bool, icon: &str, hint: &str) -> bool {
    style::icon_button_enabled(ui, icon, BUTTON, hint, enabled).clicked()
}

/// One of several choices.
pub fn icon_choice(ui: &mut Ui, icon: &str, hint: &str, is_chosen: bool) -> bool {
    style::icon_toggle(ui, icon, BUTTON, is_chosen, hint).clicked()
}

/// "Width × height" the way it is shown everywhere.
pub fn size_text(width: impl std::fmt::Display, height: impl std::fmt::Display) -> String {
    format!("{width} × {height} px")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_reach_every_value_they_show() {
        let gamma = SliderRow {
            min: 0.1,
            max: 10.0,
            decimals: 2,
            logarithmic: Some(0.1),
            ..SliderRow::percent("", "", 0.0, 0.0)
        };
        for row in [
            SliderRow::percent("", "", -1.0, 0.0),
            SliderRow::length("", "", 100.0, 0.0),
            gamma,
        ] {
            assert_eq!(row.value_at(0.0), row.min);
            assert_eq!(row.value_at(1.0), row.max);
            for value in [0.3, 0.7, 1.0] {
                let found = row.value_at(row.fraction(value));
                assert!((found - value).abs() < 1e-3, "{found} instead of {value}");
            }
        }
    }
}
