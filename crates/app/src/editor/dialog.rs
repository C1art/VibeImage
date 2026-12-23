use crate::language::tr;
use codec::Format;
use document::Document;
use egui::{Context, Ui};
use pixels::Size;

use super::{
    Close, Editor, EditorAction, ExportSettings,
    background::RemovalStep,
    tool::EXPORT_FORMATS,
    widgets::{SliderRow, size_text},
};

const MAX_SIDE: u32 = 30_000;
const BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(90.0, 30.0);

#[derive(Clone, Debug)]
pub enum EditorDialog {
    Export,
    ResizeImage {
        size: Size,
        keeps_aspect: bool,
    },
    /// The position is where the picture stays, from 0 to 2 in both directions.
    ResizeCanvas {
        size: Size,
        position: (u8, u8),
    },
    RemoveBackground(RemovalStep),
    Unsaved(Close),
}

/// How a dialog was answered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    Alternative,
    Cancel,
}

impl Editor {
    pub(super) fn show_dialog(&mut self, context: &Context, actions: &mut Vec<EditorAction>) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut answer = None;
        let response = egui::Modal::new(egui::Id::unique("editor dialog")).show(context, |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            match &mut dialog {
                EditorDialog::Export => self.show_export(ui, &mut answer),
                EditorDialog::ResizeImage { size, keeps_aspect } => {
                    ui.heading(tr("Resize image"));
                    let canvas = self.document().canvas();
                    size_fields(ui, size, keeps_aspect.then_some(canvas));
                    percent_field(ui, size, canvas);
                    ui.checkbox(keeps_aspect, tr("Keep proportions"));
                    buttons(ui, tr("Resize"), None, &mut answer);
                }
                EditorDialog::ResizeCanvas { size, position } => {
                    ui.heading(tr("Resize canvas"));
                    ui.label(tr(
                        "Changes the space around the layers, not the layers themselves.",
                    ));
                    size_fields(ui, size, None);
                    position_grid(ui, position);
                    buttons(ui, tr("Resize"), None, &mut answer);
                }
                EditorDialog::RemoveBackground(step) => {
                    self.show_background_removal(ui, step, &mut answer);
                }
                EditorDialog::Unsaved(_) => {
                    ui.heading(tr("Save your changes?"));
                    ui.label(tr(
                        "A project keeps all layers and edits, so you can continue later.",
                    ));
                    buttons(ui, tr("Save project"), Some(tr("Don't save")), &mut answer);
                }
            }
        });
        if response.should_close() {
            answer.get_or_insert(Answer::Cancel);
        }
        let is_too_large = match dialog {
            EditorDialog::ResizeImage { size, .. } | EditorDialog::ResizeCanvas { size, .. } => {
                !Document::allows(size)
            }
            _ => false,
        };
        match answer {
            None => self.dialog = Some(dialog),
            Some(Answer::Confirm) if is_too_large => self.dialog = Some(dialog),
            Some(answer) => self.answer(&dialog, answer, actions),
        }
    }

    fn answer(&mut self, dialog: &EditorDialog, answer: Answer, actions: &mut Vec<EditorAction>) {
        match (dialog, answer) {
            (EditorDialog::Export, Answer::Confirm) => {
                actions.push(EditorAction::Export(self.export));
            }
            (EditorDialog::ResizeImage { size, .. }, Answer::Confirm) => {
                self.edit(|document| document.resize(*size));
                self.selection = None;
            }
            (EditorDialog::ResizeCanvas { size, position }, Answer::Confirm) => {
                let old = self.document().canvas();
                // In whole pixels, so that nothing gets blurry.
                let shift = |old: u32, new: u32, position: u8| {
                    ((old as f32 - new as f32) * f32::from(position) / 2.0).floor()
                };
                let origin = document::Point::new(
                    shift(old.width, size.width, position.0),
                    shift(old.height, size.height, position.1),
                );
                self.edit(|document| document.crop(origin, *size));
                self.selection = None;
            }
            (EditorDialog::RemoveBackground(step), Answer::Confirm) => {
                let may_download = matches!(step, RemovalStep::AskToDownload);
                self.start_background_removal(may_download);
            }
            (EditorDialog::RemoveBackground(_), _) => self.cancel_background_removal(),
            (EditorDialog::Unsaved(close), Answer::Confirm) => {
                actions.push(EditorAction::SaveProject {
                    choose_path: false,
                    close: Some(*close),
                });
            }
            (EditorDialog::Unsaved(close), Answer::Alternative) => {
                actions.push(EditorAction::Close(*close));
            }
            _ => {}
        }
    }

    fn show_export(&mut self, ui: &mut Ui, answer: &mut Option<Answer>) {
        ui.heading(tr("Export image"));
        let canvas = self.document().canvas();
        let ExportSettings {
            format,
            quality,
            scale,
        } = &mut self.export;
        ui.horizontal(|ui| {
            for choice in EXPORT_FORMATS {
                ui.selectable_value(format, choice, choice.name());
            }
        });
        if *format == Format::Jpeg {
            let mut value = f32::from(*quality) / 100.0;
            let hint = tr("Lower quality makes smaller files");
            SliderRow::percent(tr("Quality"), hint, 0.01, 0.92).show(ui, &mut value);
            *quality = (value * 100.0).round() as u8;
            ui.weak(tr(
                "JPEG has no transparency; transparent areas become white.",
            ));
        }
        let mut value = *scale / 100.0;
        let hint = tr("Compared to the canvas");
        SliderRow::percent(tr("Size"), hint, 0.01, 1.0).show(ui, &mut value);
        *scale = value * 100.0;
        let scaled = |side: u32| ((side as f32 * *scale / 100.0).round() as u32).max(1);
        ui.weak(size_text(scaled(canvas.width), scaled(canvas.height)));
        if *format == Format::Bmp && !self.metadata.is_empty() {
            ui.weak(tr("BMP can't store camera data such as date and exposure."));
        }
        if self.document().layers().len() > 1 {
            ui.weak(tr(
                "The image won't contain separate layers. Save a project to keep them.",
            ));
        }
        buttons(ui, tr("Export"), None, answer);
    }

    pub(super) fn open_export(&mut self) {
        self.dialog = Some(EditorDialog::Export);
    }

    pub(super) fn open_resize_image(&mut self) {
        self.dialog = Some(EditorDialog::ResizeImage {
            size: self.document().canvas(),
            keeps_aspect: true,
        });
    }

    pub(super) fn open_resize_canvas(&mut self) {
        self.dialog = Some(EditorDialog::ResizeCanvas {
            size: self.document().canvas(),
            position: (1, 1),
        });
    }
}

/// The size compared to the original one.
fn percent_field(ui: &mut Ui, size: &mut Size, original: Size) {
    let max = MAX_SIDE as f32 / original.width.max(original.height) as f32 * 100.0;
    let mut percent = size.width as f32 / original.width as f32 * 100.0;
    ui.horizontal(|ui| {
        ui.label(tr("In percent"));
        let field = egui::DragValue::new(&mut percent)
            .range(0.1..=max)
            // Or small sizes would be changed while they are typed into the other fields.
            .clamp_existing_to_range(false)
            .max_decimals(1)
            .suffix("%");
        if ui.add(field).changed() {
            let scaled =
                |side: u32| ((side as f32 * percent / 100.0).round() as u32).clamp(1, MAX_SIDE);
            *size = Size::new(scaled(original.width), scaled(original.height));
        }
    });
}

/// Lets the user choose at which side or corner the picture stays.
fn position_grid(ui: &mut Ui, position: &mut (u8, u8)) {
    ui.horizontal(|ui| {
        ui.label(tr("Position of the picture"));
        egui::Grid::new("position")
            .min_col_width(0.0)
            .spacing([3.0, 3.0])
            .show(ui, |ui| {
                for y in 0..3 {
                    for x in 0..3 {
                        let is_chosen = *position == (x, y);
                        let button = egui::Button::selectable(is_chosen, "")
                            .frame_when_inactive(true)
                            .min_size([22.0, 22.0].into());
                        if ui.add(button).clicked() {
                            *position = (x, y);
                        }
                    }
                    ui.end_row();
                }
            });
    });
}

/// `aspect` is a size whose proportions must be kept.
fn size_fields(ui: &mut Ui, size: &mut Size, aspect: Option<Size>) {
    // Neither side may outgrow the limit, or the proportions would get lost.
    let limits = aspect.map_or(Size::new(MAX_SIDE, MAX_SIDE), |aspect| {
        let longest = u64::from(aspect.width.max(aspect.height));
        let limit = |side| (u64::from(MAX_SIDE) * u64::from(side) / longest).max(1) as u32;
        Size::new(limit(aspect.width), limit(aspect.height))
    });
    let field = |ui: &mut Ui, value: &mut u32, limit: u32| {
        ui.add(egui::DragValue::new(value).range(1..=limit).suffix(" px"))
            .changed()
    };
    ui.horizontal(|ui| {
        ui.label(tr("Width"));
        let width_changed = field(ui, &mut size.width, limits.width);
        ui.label(tr("Height"));
        let height_changed = field(ui, &mut size.height, limits.height);
        if let Some(aspect) = aspect {
            let ratio = f64::from(aspect.width) / f64::from(aspect.height);
            let limit = |side: f64| side.round().clamp(1.0, f64::from(MAX_SIDE)) as u32;
            if width_changed {
                size.height = limit(f64::from(size.width) / ratio);
            } else if height_changed {
                size.width = limit(f64::from(size.height) * ratio);
            }
        }
    });
    if !Document::allows(*size) {
        ui.colored_label(ui.visuals().error_fg_color, tr("This canvas is too large"));
    }
}

/// Doesn't claim more height than it needs, or dialogs whose content shrinks would keep a gap.
fn button_row(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let size = egui::Vec2::new(ui.available_width(), BUTTON_SIZE.y);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, content);
}

pub fn cancel_button(ui: &mut Ui, answer: &mut Option<Answer>) {
    button_row(ui, |ui| {
        let button = egui::Button::new(tr("Cancel")).min_size(BUTTON_SIZE);
        if ui.add(button).clicked() {
            *answer = Some(Answer::Cancel);
        }
    });
}

pub fn buttons(ui: &mut Ui, confirm: &str, alternative: Option<&str>, answer: &mut Option<Answer>) {
    button_row(ui, |ui| {
        let size = BUTTON_SIZE;
        // Enter presses the focused button instead, if there is one.
        let is_free = ui.memory(|memory| memory.focused().is_none());
        let enter = is_free && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let button = egui::Button::new(confirm).min_size(size).selected(true);
        if ui.add(button).clicked() || enter {
            *answer = Some(Answer::Confirm);
        }
        if let Some(alternative) = alternative
            && ui
                .add(egui::Button::new(alternative).min_size(size))
                .clicked()
        {
            *answer = Some(Answer::Alternative);
        }
        if ui
            .add(egui::Button::new(tr("Cancel")).min_size(size))
            .clicked()
        {
            *answer = Some(Answer::Cancel);
        }
    });
}
