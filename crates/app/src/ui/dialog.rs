use std::path::PathBuf;

use codec::{Format, Reorientation};
use egui::{Context, Key, RichText, Ui};
use library::{LanguageChoice, Settings, ThemeChoice, WheelAction};
use pixels::Size;

use crate::language::{key, tr};
use crate::tf;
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
                ui.heading(tr("Rename"));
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
                buttons(ui, tr("Rename"), commands);
            }
            Dialog::LossyRotation { losses, .. } => {
                ui.heading(tr("Save the rotation?"));
                ui.label(tr("Saving rewrites this file, and it would lose:"));
                for loss in losses {
                    ui.label(RichText::new(format!("• {}", tr(loss))));
                }
                buttons(ui, tr("Save anyway"), commands);
            }
            Dialog::NewCanvas { size, transparent } => {
                ui.heading(tr("New canvas"));
                ui.horizontal(|ui| {
                    for (label, side) in [(tr("Width"), &mut size.width), (tr("Height"), &mut size.height)]
                    {
                        ui.label(label);
                        ui.add(egui::DragValue::new(side).range(1..=16_384).suffix(" px"));
                    }
                });
                ui.checkbox(transparent, tr("Transparent background"));
                buttons(ui, tr("Create"), commands);
            }
            Dialog::Convert { files, settings } => {
                ui.heading(match files.len() {
                    1 => tr("Convert or resize this image").into(),
                    count => tf!("Convert or resize {count} images", count = count),
                });
                show_convert(ui, settings);
                ui.weak(
                    tr("The new files go into the folder Converted next to the originals, which stay as they are."),
                );
                buttons(ui, tr("Convert"), commands);
            }
            Dialog::ConvertFailures { saved, failed } => {
                ui.heading(tf!("{count} images couldn't be converted", count = failed.len()));
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for message in &*failed {
                            ui.label(message);
                        }
                    });
                ui.weak(tf!("{saved} others were saved.", saved = saved));
                ui.vertical_centered(|ui| {
                    let close = egui::Button::new(tr("Close")).min_size([96.0, 30.0].into());
                    if ui.add(close).clicked() {
                        commands.push(Command::CancelDialog);
                    }
                });
            }
            Dialog::Update { version } => {
                ui.heading(tf!("Update to VibeImage {version}?", version = version));
                ui.label(
                    tr("The new version is downloaded from GitHub. VibeImage then closes while it is installed."),
                );
                buttons(ui, tr("Update"), commands);
            }
            Dialog::Settings(settings) => {
                ui.heading(tr("Settings"));
                show_settings(ui, settings);
                buttons(ui, tr("Save"), commands);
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
        (Some(Format::WebP), key("WebP (lossless)")),
        (Some(Format::Tiff), "TIFF"),
        (None, key("Same as the original")),
    ];
    egui::Grid::new("convert")
        .num_columns(2)
        .spacing([24.0, 12.0])
        .show(ui, |ui| {
            ui.label(tr("Format"));
            let current = FORMATS
                .iter()
                .find(|(format, _)| *format == settings.format);
            egui::ComboBox::from_id_salt("format")
                .selected_text(current.map_or("", |(_, name)| tr(name)))
                .show_ui(ui, |ui| {
                    for (format, name) in FORMATS {
                        ui.selectable_value(&mut settings.format, format, tr(name));
                    }
                });
            ui.end_row();
            if matches!(settings.format, Some(Format::Jpeg) | None) {
                ui.label(tr("JPEG quality"));
                ui.add(egui::Slider::new(&mut settings.quality, 1..=100));
                ui.end_row();
            }
            ui.label(tr("Resize"));
            ui.horizontal(|ui| {
                let mut resizes = settings.max_side.is_some();
                if ui.checkbox(&mut resizes, tr("Longest side")).changed() {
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
            ui.label(tr("Theme"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut settings.theme, ThemeChoice::System, "Windows");
                ui.selectable_value(&mut settings.theme, ThemeChoice::Light, tr("Light"));
                ui.selectable_value(&mut settings.theme, ThemeChoice::Dark, tr("Dark"));
            });
            ui.end_row();
            ui.label(tr("Language"));
            egui::ComboBox::from_id_salt("language")
                .selected_text(language_name(settings.language))
                .show_ui(ui, |ui| {
                    for language in LanguageChoice::ALL {
                        let name = language_name(language);
                        ui.selectable_value(&mut settings.language, language, name);
                    }
                });
            ui.end_row();
            ui.label(tr("Mouse wheel"))
                .on_hover_text(tr("Hold Ctrl for the other one"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut settings.wheel, WheelAction::Zoom, tr("Zoom"));
                ui.selectable_value(&mut settings.wheel, WheelAction::Browse, tr("Next image"));
            });
            ui.end_row();
            ui.label(tr("Filmstrip"));
            ui.checkbox(&mut settings.filmstrip, tr("Show it below the image"));
            ui.end_row();
            ui.label(tr("Updates"));
            ui.checkbox(
                &mut settings.check_for_updates,
                tr("Look for them when the app starts"),
            );
            ui.end_row();
        });
    ui.weak(concat!("VibeImage ", env!("CARGO_PKG_VERSION")));
}

fn language_name(language: LanguageChoice) -> &'static str {
    match language {
        LanguageChoice::System => "Windows",
        LanguageChoice::English => "English",
        LanguageChoice::German => "Deutsch",
        LanguageChoice::Spanish => "Español",
        LanguageChoice::French => "Français",
    }
}

fn buttons(ui: &mut Ui, confirm: &str, commands: &mut Vec<Command>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let size = [96.0, 30.0].into();
        let confirm = egui::Button::new(confirm).min_size(size).selected(true);
        let is_confirmed =
            ui.add(confirm).clicked() || ui.input(|input| input.key_pressed(Key::Enter));
        let cancel = egui::Button::new(tr("Cancel")).min_size(size);
        // Enter also presses a button that was reached with Tab.
        if ui.add(cancel).clicked() {
            commands.push(Command::CancelDialog);
        } else if is_confirmed {
            commands.push(Command::ConfirmDialog);
        }
    });
}
