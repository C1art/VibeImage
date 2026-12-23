use winit::{
    event::KeyEvent,
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
};

use super::{Editor, EditorAction, Tool, selection::Selection, tool::MAX_BRUSH};

pub const ZOOM_STEP: f32 = 1.25;
const BRUSH_STEP: f32 = 1.2;

impl Editor {
    /// Handles shortcuts; not called while a text field has the keyboard.
    pub fn on_key(&mut self, event: &KeyEvent, modifiers: ModifiersState) -> Option<EditorAction> {
        if self.dialog.is_some() || self.shows_help || modifiers.alt_key() || modifiers.super_key()
        {
            return None;
        }
        if modifiers.control_key() {
            return self.on_control_key(event, modifiers.shift_key());
        }
        // Many keyboards have other letters where the brackets are.
        match event.physical_key {
            PhysicalKey::Code(KeyCode::BracketLeft) => {
                self.scale_brush(1.0 / BRUSH_STEP);
                return None;
            }
            PhysicalKey::Code(KeyCode::BracketRight) => {
                self.scale_brush(BRUSH_STEP);
                return None;
            }
            _ => {}
        }
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::Delete | NamedKey::Backspace) => self.delete(),
            Key::Named(NamedKey::Enter) if self.crop.is_some() => self.apply_crop(),
            Key::Named(NamedKey::Escape) => self.cancel(),
            Key::Named(NamedKey::ArrowLeft) => self.nudge(-1.0, 0.0, modifiers),
            Key::Named(NamedKey::ArrowRight) => self.nudge(1.0, 0.0, modifiers),
            Key::Named(NamedKey::ArrowUp) => self.nudge(0.0, -1.0, modifiers),
            Key::Named(NamedKey::ArrowDown) => self.nudge(0.0, 1.0, modifiers),
            Key::Named(NamedKey::F1) => self.shows_help = true,
            Key::Named(NamedKey::F2) => self.start_renaming(),
            Key::Character("+" | "=") => self.view.zoom_by(ZOOM_STEP, self.view.center()),
            Key::Character("-") => self.view.zoom_by(1.0 / ZOOM_STEP, self.view.center()),
            Key::Character("0") => self.view.fit(),
            Key::Character("1") => self.view.zoom_to(1.0, self.view.center()),
            Key::Character(letter) => {
                let tool = Tool::ALL
                    .into_iter()
                    .find(|tool| tool.key().name().eq_ignore_ascii_case(letter));
                if let Some(tool) = tool.filter(|_| !event.repeat) {
                    self.set_tool(tool);
                }
            }
            _ => {}
        }
        None
    }

    fn on_control_key(&mut self, event: &KeyEvent, shift: bool) -> Option<EditorAction> {
        // Brackets need other keys on many keyboards, so these go by their place instead.
        match event.physical_key {
            PhysicalKey::Code(KeyCode::BracketRight) => {
                self.move_selected(1);
                return None;
            }
            PhysicalKey::Code(KeyCode::BracketLeft) => {
                self.move_selected(-1);
                return None;
            }
            _ => {}
        }
        let Key::Character(letter) = event.logical_key.as_ref() else {
            return None;
        };
        match (letter.to_ascii_lowercase().as_str(), shift) {
            ("z", false) => self.undo(),
            ("y", false) | ("z", true) => self.redo(),
            ("s", _) => {
                return Some(EditorAction::SaveProject {
                    choose_path: shift,
                    close: None,
                });
            }
            ("e", false) => self.open_export(),
            ("o", false) => return Some(EditorAction::AddImages),
            ("n", true) => self.add_paint_layer(),
            ("c", false) => return self.copy(),
            ("c", true) => return self.copy_visible(),
            ("x", false) => return self.cut(),
            ("v", false) => return Some(EditorAction::Paste),
            ("j", false) => self.duplicate(),
            ("a", false) => self.select_all(),
            ("i", true) => self.invert_selection(),
            ("d", false) => self.selection = None,
            ("0", _) => self.view.fit(),
            ("1", _) => self.view.zoom_to(1.0, self.view.center()),
            ("+" | "=", _) => self.view.zoom_by(ZOOM_STEP, self.view.center()),
            ("-", _) => self.view.zoom_by(1.0 / ZOOM_STEP, self.view.center()),
            _ => {}
        }
        None
    }

    pub(super) fn select_all(&mut self) {
        self.selection = Some(Selection::all(self.document().canvas()));
    }

    fn cancel(&mut self) {
        if self.cancel_drag() {
            // The next press deals with the rest.
        } else if self.crop.is_some() {
            self.set_tool(Tool::Move);
        } else {
            self.selection = None;
        }
    }

    fn scale_brush(&mut self, factor: f32) {
        let diameter = &mut self.settings.brush_diameter;
        *diameter = (*diameter * factor).clamp(1.0, MAX_BRUSH);
    }

    fn nudge(&mut self, x: f32, y: f32, modifiers: ModifiersState) {
        let distance = if modifiers.shift_key() { 10.0 } else { 1.0 };
        if self.tool == Tool::Select
            && let Some(selection) = &self.selection
        {
            self.selection = Some(selection.moved(x * distance, y * distance));
        } else if let Some(id) = self.selected {
            self.edit_continuously(id, "nudge", |layer| {
                layer.transform.center.x += x * distance;
                layer.transform.center.y += y * distance;
            });
        }
    }
}
