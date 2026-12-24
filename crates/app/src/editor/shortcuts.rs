//! The shortcuts of the editor, for the overview of all of them.

use crate::{language::key, ui::ShortcutGroup};

pub const EDITOR_SHORTCUTS: [ShortcutGroup; 4] = [
    (
        key("Moving layers"),
        &[
            (key("Move straight, or resize freely"), "Shift"),
            (key("Turn snapping off, or on"), "Ctrl"),
            (key("Move by a pixel, with Shift by ten"), key("Arrow keys")),
            (key("Change text"), key("Double-click")),
            (key("Duplicate"), "Ctrl+J"),
            (key("Move down or up"), "Ctrl+[  Ctrl+]"),
            (key("Rename"), "F2"),
            (key("Delete layer"), "Del"),
        ],
    ),
    (
        key("Selecting"),
        &[
            (key("Add to the selection"), "Shift"),
            (key("Remove from the selection"), "Alt"),
            (key("Select all or nothing"), "Ctrl+A  Ctrl+D"),
            (key("Invert the selection"), "Ctrl+Shift+I"),
            (key("Copy or cut from the layer"), "Ctrl+C  Ctrl+X"),
            (key("Copy all layers"), "Ctrl+Shift+C"),
            (key("Paste as a new layer"), "Ctrl+V"),
            (key("Clear the area"), "Del"),
        ],
    ),
    (
        key("Painting"),
        &[
            (key("Change the size"), "[  ]"),
            (key("Draw a straight line"), key("Shift+click")),
            (key("Pick a color, or the place to clone"), key("Alt+click")),
        ],
    ),
    (
        key("View and files"),
        &[
            (key("Zoom"), key("Mouse wheel")),
            (key("Move the view"), key("Space and drag")),
            (key("Fit the window, or 100%"), "0  1"),
            (key("Undo and redo"), "Ctrl+Z  Ctrl+Y"),
            (key("Save project"), "Ctrl+S"),
            (key("Export image"), "Ctrl+E"),
        ],
    ),
];
