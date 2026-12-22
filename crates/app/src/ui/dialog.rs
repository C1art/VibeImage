use std::path::PathBuf;

use codec::Reorientation;
use egui::{Context, Key, RichText, Ui};

use crate::command::Command;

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
        }
    });
    if response.should_close() {
        commands.push(Command::CancelDialog);
    }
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
