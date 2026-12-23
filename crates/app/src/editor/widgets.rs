//! Small controls that the editor's bars and panels are made of.

use egui::{Response, RichText, Ui, Vec2};

use crate::language::tr;

const LABEL_WIDTH: f32 = 86.0;
const VALUE_WIDTH: f32 = 52.0;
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
            done: response.drag_stopped() || response.lost_focus(),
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
    /// Finer steps for small values. The number is the smallest one above zero.
    pub logarithmic: Option<f32>,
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
        }
    }

    pub fn show(self, ui: &mut Ui, value: &mut f32) -> Change {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let width = ui.available_width();
            row_label(ui, self.label);
            ui.spacing_mut().slider_width = width - LABEL_WIDTH - VALUE_WIDTH - 12.0;
            self.controls(ui, value)
        })
        .inner
    }

    /// As compact as possible, for the bar above the canvas.
    pub fn show_in_bar(self, ui: &mut Ui, value: &mut f32) -> Change {
        ui.spacing_mut().slider_width = 90.0;
        ui.add_space(4.0);
        ui.label(self.label).on_hover_text(self.hint);
        self.controls(ui, value)
    }

    fn controls(self, ui: &mut Ui, value: &mut f32) -> Change {
        let (min, max) = (self.min * self.factor, self.max * self.factor);
        let mut shown = *value * self.factor;
        let mut slider = egui::Slider::new(&mut shown, min..=max)
            .show_value(false)
            .clamping(egui::SliderClamping::Edits);
        if let Some(smallest) = self.logarithmic {
            slider = slider
                .logarithmic(true)
                .smallest_positive(f64::from(smallest * self.factor));
        }
        let reset = tr("Double-click to reset");
        let hint = if self.hint.is_empty() {
            reset.to_owned()
        } else {
            format!("{}\n{reset}", self.hint)
        };
        let slider = ui.add(slider).on_hover_text(hint);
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
            .add_sized([VALUE_WIDTH, 20.0], number)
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
    let size = Vec2::new(LABEL_WIDTH, 20.0);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.add(egui::Label::new(text).truncate().selectable(false));
        },
    );
}

pub fn icon_button(ui: &mut Ui, icon: &str, hint: &str, selected: bool) -> bool {
    let label = RichText::new(icon).size(18.0);
    let button = egui::Button::selectable(selected, label).min_size([32.0, 30.0].into());
    ui.add(button)
        .on_hover_text(hint)
        .on_disabled_hover_text(hint)
        .clicked()
}

pub fn enabled_icon_button(ui: &mut Ui, enabled: bool, icon: &str, hint: &str) -> bool {
    ui.add_enabled_ui(enabled, |ui| icon_button(ui, icon, hint, false))
        .inner
}

/// An entry of a menu with its shortcut. Closes the menu when it is chosen.
pub fn menu_entry(ui: &mut Ui, enabled: bool, icon: &str, text: &str, shortcut: &str) -> bool {
    let button =
        egui::Button::new(format!("{icon}  {text}")).shortcut_text(shortcut_text(shortcut));
    let is_chosen = ui.add_enabled(enabled, button).clicked();
    if is_chosen {
        ui.close();
    }
    is_chosen
}

/// Shortcuts with the names that keys have on keyboards of the current language.
pub fn shortcut_text(english: &str) -> String {
    english
        .replace("Ctrl", tr("Ctrl"))
        .replace("Shift", tr("Shift"))
        .replace("Del", tr("Del"))
}

/// "Width × height" the way it is shown everywhere.
pub fn size_text(width: impl std::fmt::Display, height: impl std::fmt::Display) -> String {
    format!("{width} × {height} px")
}
