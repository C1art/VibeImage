//! An overview of all shortcuts.

use egui::{Context, RichText, Ui};

use super::{Editor, tool::Tool, widgets::shortcut_text};
use crate::language::{key, tr};

type Shortcuts = &'static [(&'static str, &'static str)];

const GROUPS: [(&str, Shortcuts); 4] = [
    (
        key("Moving layers"),
        &[
            ("Shift", key("Move straight, or resize freely")),
            ("Ctrl", key("Turn snapping off, or on")),
            (key("Arrow keys"), key("Move by a pixel, with Shift by ten")),
            (key("Double-click"), key("Change text")),
            ("Ctrl+J", key("Duplicate")),
            ("Ctrl+[  Ctrl+]", key("Move down or up")),
            ("F2", key("Rename")),
            ("Del", key("Delete layer")),
        ],
    ),
    (
        key("Selecting"),
        &[
            ("Shift", key("Add to the selection")),
            ("Alt", key("Remove from the selection")),
            ("Ctrl+A  Ctrl+D", key("Select all or nothing")),
            ("Ctrl+Shift+I", key("Invert the selection")),
            ("Ctrl+C  Ctrl+X", key("Copy or cut from the layer")),
            ("Ctrl+Shift+C", key("Copy all layers")),
            ("Ctrl+V", key("Paste as a new layer")),
            ("Del", key("Clear the area")),
        ],
    ),
    (
        key("Painting"),
        &[
            ("[  ]", key("Change the size")),
            (key("Shift+click"), key("Draw a straight line")),
            (key("Alt+click"), key("Pick a color, or the place to clone")),
        ],
    ),
    (
        key("View and files"),
        &[
            (key("Mouse wheel"), key("Zoom")),
            (key("Space and drag"), key("Move the view")),
            ("0  1", key("Fit the window, or 100%")),
            ("Ctrl+Z  Ctrl+Y", key("Undo and redo")),
            ("Ctrl+S", key("Save project")),
            ("Ctrl+E", key("Export image")),
        ],
    ),
];

impl Editor {
    pub(super) fn show_help(&mut self, context: &Context) {
        if !self.shows_help {
            return;
        }
        let response = egui::Modal::new(egui::Id::unique("shortcuts")).show(context, |ui| {
            ui.set_width(660.0);
            ui.heading(tr("Shortcuts"));
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                show_tools(&mut columns[0]);
                for (index, group) in GROUPS.iter().enumerate() {
                    // The short groups go below the tools.
                    let column = usize::from(index != 2);
                    show_group(&mut columns[column], group);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = egui::Button::new(tr("Close")).min_size([90.0, 30.0].into());
                ui.add(close).clicked()
            })
            .inner
        });
        if response.should_close() || response.inner {
            self.shows_help = false;
        }
    }
}

fn show_tools(ui: &mut Ui) {
    ui.strong(tr("Tools"));
    egui::Grid::new("tools").num_columns(2).show(ui, |ui| {
        for tool in Tool::ALL {
            ui.label(RichText::new(tool.key().name()).monospace());
            ui.label(tool.name());
            ui.end_row();
        }
    });
    ui.add_space(10.0);
}

fn show_group(ui: &mut Ui, (title, shortcuts): &(&'static str, Shortcuts)) {
    ui.strong(tr(title));
    egui::Grid::new(title).num_columns(2).show(ui, |ui| {
        for (keys, action) in *shortcuts {
            ui.label(RichText::new(shortcut_text(tr(keys))).monospace());
            ui.label(tr(action));
            ui.end_row();
        }
    });
    ui.add_space(10.0);
}
