//! An overview of all shortcuts, of the viewer or of the editor.

use egui::{Align2, Context, Id, ScrollArea, Ui, Vec2};

use super::parts::shortcut_text;
use crate::editor::{EDITOR_SHORTCUTS, Tool};
use crate::language::{key, tr};

const WIDTH: f32 = 420.0;

/// A title, and what the shortcuts do together with their keys.
pub type Group = (&'static str, &'static [(&'static str, &'static str)]);

const VIEWER: [Group; 3] = [
    (
        key("Viewing"),
        &[
            (key("Previous or next image"), "Left  Right"),
            (key("Zoom in or out"), "+  -"),
            (key("Fit the window, or 100%"), "0  1"),
            (key("Rotate"), "R  Shift+R"),
            (key("Flip"), "H  V"),
            (key("Play or pause"), "Space"),
            (key("Fullscreen"), "F  F11"),
            (key("Image details"), "Tab  I"),
        ],
    ),
    (
        key("Folder"),
        &[
            (key("All images"), "G"),
            (key("Filmstrip"), "T"),
            (key("Slideshow"), "F5"),
        ],
    ),
    (
        key("File"),
        &[
            (key("Open"), "Ctrl+O"),
            (key("Open in the editor"), "E"),
            (key("Remove background"), "B"),
            (key("New canvas"), "Ctrl+N"),
            (key("Save rotation"), "Ctrl+S"),
            (key("Copy image"), "Ctrl+C"),
            (key("Copy path"), "Ctrl+Shift+C"),
            (key("Paste image"), "Ctrl+V"),
            (key("Print"), "Ctrl+P"),
            (key("Rename"), "F2"),
            (key("Delete"), "Del"),
            (key("Show in Explorer"), "Ctrl+E"),
            (key("Close the file"), "Ctrl+W"),
            (key("Settings"), "Ctrl+,"),
        ],
    ),
];

pub(super) fn show(context: &Context, is_open: &mut bool, in_editor: bool) {
    let height = (context.content_rect().height() * 0.75).clamp(200.0, 600.0);
    style::window(tr("Shortcuts"))
        .id(Id::unique("shortcuts"))
        .open(is_open)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(context, |ui| {
            ui.set_width(WIDTH);
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink(false)
                .show(ui, |ui| {
                    // Leaves space for the scroll bar.
                    ui.set_width(WIDTH - 14.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if in_editor {
                        show_tools(ui);
                        EDITOR_SHORTCUTS
                            .iter()
                            .for_each(|group| show_group(ui, group));
                    } else {
                        VIEWER.iter().for_each(|group| show_group(ui, group));
                    }
                });
        });
}

fn show_tools(ui: &mut Ui) {
    style::section_title(ui, tr("Tools"));
    for tool in Tool::ALL {
        style::shortcut_row(ui, tool.name(), tool.key().name());
    }
    ui.add_space(14.0);
}

fn show_group(ui: &mut Ui, (title, shortcuts): &Group) {
    style::section_title(ui, tr(title));
    for (what, keys) in *shortcuts {
        let keys = shortcut_text(tr(keys))
            .replace("Left", "←")
            .replace("Right", "→");
        style::shortcut_row(ui, tr(what), &keys);
    }
    ui.add_space(14.0);
}
