use std::path::PathBuf;

use codec::{Format, Reorientation};
use egui::{Context, Key, RichText, Ui};
use library::{Settings, ThemeChoice, WheelAction};
use pixels::Size;

use crate::{command::Command, convert::ConvertSettings};

/// A question that has to be answered before going on.
#[derive(Clone, Debug)]
pub enum Dialog {
    Rename {
        path: PathBuf,
        name: String,
    },
    LossyRotation {
        path: PathBuf,
        change: Reorientation,
        losses: Vec<&'static str>,
    },
    Settings(Settings),
    Update {
        version: String,
    },
    Convert {
        files: Vec<PathBuf>,
        settings: ConvertSettings,
    },
    ConvertFailures {
        saved: usize,
        failed: Vec<String>,
    },
    NewCanvas {
        size: Size,
        transparent: bool,
    },
}

pub(super) fn show(context: &Context, dialog: &mut Dialog, commands: &mut Vec<Command>) {
    let response = egui::Modal::new(egui::Id::unique("dialog")).show(context, |ui| {
        ui.set_width(360.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        match dialog {
            Dialog::Rename { path, name } => {
                ui.heading("Rename");
                let stem_length = PathBuf::from(&*name)
                    .file_stem()
                    .map_or(0, |stem| stem.to_string_lossy().chars().count());
                let is_untouched = path.file_name().is_some_and(|old| *old == **name);
                let mut output = egui::TextEdit::singleline(name)
                    .desired_width(f32::INFINITY)
                    .show(ui);
                if is_untouched && !output.response.has_focus() {
                    output.response.request_focus();
                    // Select the name but not the extension, as Explorer does.
                    let range = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(stem_length),
                    );
                    output.state.cursor.set_char_range(Some(range));
                    output.state.store(ui.ctx(), output.response.id);
                }
                buttons(ui, "Rename", commands);
            }
            Dialog::LossyRotation { losses, .. } => {
                ui.heading("Save the rotation?");
                ui.label("Saving rewrites this file, and it would lose:");
                for loss in losses {
                    ui.label(RichText::new(format!("• {loss}")));
                }
                buttons(ui, "Save anyway", commands);
            }
            Dialog::NewCanvas { size, transparent } => {
                ui.heading("New canvas");
                ui.horizontal(|ui| {
                    for (label, side) in [("Width", &mut size.width), ("Height", &mut size.height)]
                    {
                        ui.label(label);
                        ui.add(egui::DragValue::new(side).range(1..=16_384).suffix(" px"));
                    }
                });
                ui.checkbox(transparent, "Transparent background");
                buttons(ui, "Create", commands);
            }
            Dialog::Convert { files, settings } => {
                ui.heading(match files.len() {
                    1 => "Convert or resize this image".into(),
                    count => format!("Convert or resize {count} images"),
                });
                show_convert(ui, settings);
                ui.weak(
                    "The new files go into a folder named \"Converted\" next to the originals, \
                     which stay as they are.",
                );
                buttons(ui, "Convert", commands);
            }
            Dialog::ConvertFailures { saved, failed } => {
                ui.heading(format!("{} images couldn't be converted", failed.len()));
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for message in &*failed {
                            ui.label(message);
                        }
                    });
                ui.weak(format!("{saved} others were saved."));
                ui.vertical_centered(|ui| {
                    let close = egui::Button::new("Close").min_size([96.0, 30.0].into());
                    if ui.add(close).clicked() {
                        commands.push(Command::CancelDialog);
                    }
                });
            }
            Dialog::Update { version } => {
                ui.heading(format!("Update to VibeImage {version}?"));
                ui.label(
                    "The new version is downloaded from GitHub. VibeImage then closes while it \
                     is installed.",
                );
                buttons(ui, "Update", commands);
            }
            Dialog::Settings(settings) => {
                ui.heading("Settings");
                show_settings(ui, settings);
                buttons(ui, "Save", commands);
            }
        }
    });
    if response.should_close() {
        commands.push(Command::CancelDialog);
    }
}

fn show_convert(ui: &mut Ui, settings: &mut ConvertSettings) {
    const FORMATS: [(Option<Format>, &str); 5] = [
        (Some(Format::Jpeg), "JPEG"),
        (Some(Format::Png), "PNG"),
        (Some(Format::WebP), "WebP (lossless)"),
        (Some(Format::Tiff), "TIFF"),
        (None, "Same as the original"),
    ];
    egui::Grid::new("convert")
        .num_columns(2)
        .spacing([24.0, 12.0])
        .show(ui, |ui| {
            ui.label("Format");
            let current = FORMATS
                .iter()
                .find(|(format, _)| *format == settings.format);
            egui::ComboBox::from_id_salt("format")
                .selected_text(current.map_or("", |(_, name)| name))
                .show_ui(ui, |ui| {
                    for (format, name) in FORMATS {
                        ui.selectable_value(&mut settings.format, format, name);
                    }
                });
            ui.end_row();
            if matches!(settings.format, Some(Format::Jpeg) | None) {
                ui.label("JPEG quality");
                ui.add(egui::Slider::new(&mut settings.quality, 1..=100));
                ui.end_row();
            }
            ui.label("Resize");
            ui.horizontal(|ui| {
                let mut resizes = settings.max_side.is_some();
                if ui.checkbox(&mut resizes, "Longest side").changed() {
                    settings.max_side = resizes.then_some(1920);
                }
                if let Some(side) = &mut settings.max_side {
                    ui.add(egui::DragValue::new(side).range(16..=16_384).suffix(" px"));
                }
            });
            ui.end_row();
        });
}

fn show_settings(ui: &mut Ui, settings: &mut Settings) {
    egui::Grid::new("settings")
        .num_columns(2)
        .spacing([24.0, 12.0])
        .show(ui, |ui| {
            ui.label("Theme");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut settings.theme, ThemeChoice::System, "Windows");
                ui.selectable_value(&mut settings.theme, ThemeChoice::Light, "Light");
                ui.selectable_value(&mut settings.theme, ThemeChoice::Dark, "Dark");
            });
            ui.end_row();
            ui.label("Mouse wheel")
                .on_hover_text("Hold Ctrl for the other one");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut settings.wheel, WheelAction::Zoom, "Zoom");
                ui.selectable_value(&mut settings.wheel, WheelAction::Browse, "Next image");
            });
            ui.end_row();
            ui.label("Filmstrip");
            ui.checkbox(&mut settings.filmstrip, "Show it below the image");
            ui.end_row();
            ui.label("Updates");
            ui.checkbox(&mut settings.check_for_updates, "Look for them once a day");
            ui.end_row();
        });
    ui.weak(concat!("VibeImage ", env!("CARGO_PKG_VERSION")));
}

fn buttons(ui: &mut Ui, confirm: &str, commands: &mut Vec<Command>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let size = [96.0, 30.0].into();
        let confirm = egui::Button::new(confirm).min_size(size).selected(true);
        if ui.add(confirm).clicked() || ui.input(|input| input.key_pressed(Key::Enter)) {
            commands.push(Command::ConfirmDialog);
        }
        if ui.add(egui::Button::new("Cancel").min_size(size)).clicked() {
            commands.push(Command::CancelDialog);
        }
    });
}
