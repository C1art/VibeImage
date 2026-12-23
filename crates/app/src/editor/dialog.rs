use crate::language::tr;
use codec::Format;
use document::Document;
use egui::{Context, Ui};
use pixels::Size;

use super::{Close, Editor, EditorAction, ExportSettings};

const EXPORT_FORMATS: [Format; 5] = [
    Format::Png,
    Format::Jpeg,
    Format::WebP,
    Format::Bmp,
    Format::Tiff,
];
const MAX_SIDE: u32 = 30_000;

#[derive(Clone, Debug)]
pub enum EditorDialog {
    Export,
    ResizeImage { size: Size, keeps_aspect: bool },
    ResizeCanvas { size: Size },
    Unsaved(Close),
}

/// How a dialog was answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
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
                    ui.checkbox(keeps_aspect, tr("Keep proportions"));
                    buttons(ui, tr("Resize"), None, &mut answer);
                }
                EditorDialog::ResizeCanvas { size } => {
                    ui.heading(tr("Resize canvas"));
                    ui.label(tr(
                        "Changes the space around the layers, not the layers themselves.",
                    ));
                    size_fields(ui, size, None);
                    buttons(ui, tr("Resize"), None, &mut answer);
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
            EditorDialog::ResizeImage { size, .. } | EditorDialog::ResizeCanvas { size } => {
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
            (EditorDialog::ResizeCanvas { size }, Answer::Confirm) => {
                let old = self.document().canvas();
                // Grows and shrinks evenly on both sides, in whole pixels.
                let shift = |old: u32, new: u32| ((old as f32 - new as f32) / 2.0).floor();
                let origin = document::Point::new(
                    shift(old.width, size.width),
                    shift(old.height, size.height),
                );
                self.edit(|document| document.crop(origin, *size));
                self.selection = None;
            }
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
            ui.add(egui::Slider::new(quality, 1..=100).text(tr("Quality")));
            ui.weak(tr(
                "JPEG has no transparency; transparent areas become white.",
            ));
        }
        ui.add(
            egui::Slider::new(scale, 1.0..=100.0)
                .suffix("%")
                .fixed_decimals(0)
                .text(tr("Size")),
        );
        let scaled = |side: u32| ((side as f32 * *scale / 100.0).round() as u32).max(1);
        ui.weak(format!(
            "{} × {} px",
            scaled(canvas.width),
            scaled(canvas.height)
        ));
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
        });
    }
}

/// `aspect` is a size whose proportions must be kept.
fn size_fields(ui: &mut Ui, size: &mut Size, aspect: Option<Size>) {
    let field = |ui: &mut Ui, value: &mut u32| {
        ui.add(
            egui::DragValue::new(value)
                .range(1..=MAX_SIDE)
                .suffix(" px"),
        )
        .changed()
    };
    ui.horizontal(|ui| {
        ui.label(tr("Width"));
        let width_changed = field(ui, &mut size.width);
        ui.label(tr("Height"));
        let height_changed = field(ui, &mut size.height);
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

fn buttons(ui: &mut Ui, confirm: &str, alternative: Option<&str>, answer: &mut Option<Answer>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let size = [90.0, 30.0].into();
        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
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
