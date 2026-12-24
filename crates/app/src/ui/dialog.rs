use std::path::PathBuf;

use codec::{Format, Reorientation};
use egui::{Context, RichText, Ui};
use pixels::Size;
use style::{dialog_title, section_title};

use super::parts::{Answer, answer_buttons, hint, show_modal, single_button};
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
    let answer = show_modal(context, "dialog", 380.0, |ui, answer| {
        match dialog {
            Dialog::Rename { path, name } => {
                dialog_title(ui, tr("Rename"));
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
                answer_buttons(ui, tr("Rename"), None, answer);
            }
            Dialog::LossyRotation { losses, .. } => {
                dialog_title(ui, tr("Save the rotation?"));
                ui.label(tr("Saving rewrites this file, and it would lose:"));
                for loss in losses {
                    ui.label(RichText::new(format!("• {}", tr(loss))));
                }
                answer_buttons(ui, tr("Save anyway"), None, answer);
            }
            Dialog::NewCanvas { size, transparent } => {
                dialog_title(ui, tr("New canvas"));
                ui.horizontal(|ui| {
                    for (label, side) in [
                        (tr("Width"), &mut size.width),
                        (tr("Height"), &mut size.height),
                    ] {
                        ui.label(label);
                        ui.add(egui::DragValue::new(side).range(1..=16_384).suffix(" px"));
                    }
                });
                style::toggle(ui, transparent, tr("Transparent background"));
                answer_buttons(ui, tr("Create"), None, answer);
            }
            Dialog::Convert { files, settings } => {
                let title = match files.len() {
                    1 => tr("Convert or resize this image").into(),
                    count => tf!("Convert or resize {count} images", count = count),
                };
                dialog_title(ui, &title);
                show_convert(ui, settings);
                hint(
                    ui,
                    tr(
                        "The new files go into the folder Converted next to the originals, which stay as they are.",
                    ),
                );
                answer_buttons(ui, tr("Convert"), None, answer);
            }
            Dialog::ConvertFailures { saved, failed } => {
                dialog_title(
                    ui,
                    &tf!("{count} images couldn't be converted", count = failed.len()),
                );
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for message in &*failed {
                            ui.label(message);
                        }
                    });
                hint(ui, tf!("{saved} others were saved.", saved = saved));
                single_button(ui, tr("Close"), answer);
            }
        }
    });
    commands.extend(answer.map(|answer| match answer {
        Answer::Confirm => Command::ConfirmDialog,
        Answer::Alternative | Answer::Cancel => Command::CancelDialog,
    }));
}

fn show_convert(ui: &mut Ui, settings: &mut ConvertSettings) {
    const FORMATS: [(Option<Format>, &str); 5] = [
        (Some(Format::Jpeg), "JPEG"),
        (Some(Format::Png), "PNG"),
        (Some(Format::WebP), key("WebP (lossless)")),
        (Some(Format::Tiff), "TIFF"),
        (None, key("Same as the original")),
    ];
    section_title(ui, tr("Format"));
    let names = FORMATS.map(|(_, name)| tr(name));
    let picked = FORMATS
        .iter()
        .position(|(format, _)| *format == settings.format);
    if let Some(index) = style::chips(ui, &names, picked) {
        settings.format = FORMATS[index].0;
    }
    if matches!(settings.format, Some(Format::Jpeg) | None) {
        section_title(ui, tr("JPEG quality"));
        ui.horizontal(|ui| {
            let mut share = f32::from(settings.quality) / 100.0;
            if style::slider(ui, &mut share, 0.0, 260.0).changed() {
                settings.quality = (share * 100.0).round().max(1.0) as u8;
            }
            ui.add(egui::DragValue::new(&mut settings.quality).range(1..=100));
        });
    }
    section_title(ui, tr("Resize"));
    ui.horizontal(|ui| {
        let mut resizes = settings.max_side.is_some();
        if style::toggle(ui, &mut resizes, tr("Longest side")).changed() {
            settings.max_side = resizes.then_some(1920);
        }
        if let Some(side) = &mut settings.max_side {
            ui.add(egui::DragValue::new(side).range(16..=16_384).suffix(" px"));
        }
    });
}
