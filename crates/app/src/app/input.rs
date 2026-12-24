//! What keys and the mouse do outside of the interface.

use std::time::{Duration, Instant};

use library::WheelAction;
use winit::{
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta},
    keyboard::{Key, NamedKey},
    window::CursorIcon,
};

use super::{App, ZOOM_STEP};
use crate::{command::Command, ui::Interface, view::Point};

const DOUBLE_CLICK: Duration = Duration::from_millis(400);

pub(super) struct Pointer {
    /// In the window.
    position: Point,
    /// When it was moved last.
    pub moved: Instant,
    pub dragging: bool,
    /// Scrolling that wasn't enough for a whole step yet; touchpads report tiny ones.
    scrolled: f32,
    last_click: Option<(Instant, Point)>,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            position: [0.0; 2],
            moved: Instant::now(),
            dragging: false,
            scrolled: 0.0,
            last_click: None,
        }
    }
}

impl App {
    /// Where the pointer is on the part of the window that belongs to the image.
    fn pointer_on_image(&self) -> Point {
        let ([left, top], _) = self.image_area();
        let [x, y] = self.pointer.position;
        [x - left, y - top]
    }

    /// Whether the interface shouldn't get a key, although it could use it.
    pub(super) fn keeps_key(&self, event: &KeyEvent) -> bool {
        // Moving the focus around would keep all other keys from the viewer.
        event.logical_key == Key::Named(NamedKey::Tab)
            && self.editor.is_none()
            && self.dialog.is_none()
            && !self.settings_open
            && !self.shortcuts_open
    }

    pub(super) fn on_key(&mut self, event: &KeyEvent) {
        let wants = |test: fn(&Interface) -> bool| self.interface.as_ref().is_some_and(test);
        let is_typing = wants(Interface::wants_keyboard);
        let has_popup = wants(Interface::has_popup);
        let is_asked = match &self.editor {
            Some(editor) => editor.has_dialog(),
            None => self.dialog.is_some(),
        };
        if is_asked {
            return;
        }
        if let Some(command) = Command::from_global_key(event, self.modifiers) {
            self.run(command);
            return;
        }
        let has_window = self.settings_open || self.shortcuts_open;
        if has_window && !has_popup && event.logical_key == Key::Named(NamedKey::Escape) {
            if self.shortcuts_open {
                self.shortcuts_open = false;
            } else {
                self.settings_open = false;
            }
            self.request_redraw();
            return;
        }
        if is_typing || (has_window && event.logical_key == Key::Named(NamedKey::Tab)) {
            return;
        }
        if let Some(editor) = &mut self.editor {
            if let Some(action) = editor.on_key(event, self.modifiers) {
                self.run_editor_action(action);
            }
            self.request_redraw();
        } else if self.gallery.is_some() {
            self.on_gallery_key(event);
        } else if let Some(command) = Command::from_key(event, self.modifiers) {
            self.run(command);
        }
    }

    pub(super) fn on_mouse_button(&mut self, state: ElementState, button: MouseButton) {
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                let now = Instant::now();
                let position = self.pointer.position;
                let is_double = self.pointer.last_click.is_some_and(|(time, place)| {
                    now - time < DOUBLE_CLICK
                        && (0..2).all(|axis| (place[axis] - position[axis]).abs() < 6.0)
                });
                self.pointer.dragging = !is_double;
                self.pointer.last_click = (!is_double).then_some((now, position));
                let anchor = self.pointer_on_image();
                if is_double && let Some(shown) = &mut self.shown {
                    shown.view.toggle_actual_size(anchor);
                    self.tell_zoom();
                    self.request_redraw();
                }
            }
            (MouseButton::Left, ElementState::Released) => self.pointer.dragging = false,
            (MouseButton::Back, ElementState::Pressed) => self.browse(-1),
            (MouseButton::Forward, ElementState::Pressed) => self.browse(1),
            _ => {}
        }
        self.update_cursor();
    }

    pub(super) fn on_cursor_moved(&mut self, position: Point) {
        let previous = self.pointer.position;
        // Windows also reports moves when only the cursor itself has changed.
        if position == previous {
            return;
        }
        self.pointer.position = position;
        self.pointer.moved = Instant::now();
        if self.pointer.dragging
            && let Some(shown) = &mut self.shown
        {
            shown
                .view
                .pan([position[0] - previous[0], position[1] - previous[1]]);
            self.request_redraw();
        }
    }

    pub(super) fn on_scroll(&mut self, delta: MouseScrollDelta) {
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(delta) => delta.y as f32 / 60.0,
        };
        let browses =
            (self.library.settings.wheel == WheelAction::Browse) != self.modifiers.control_key();
        let anchor = self.pointer_on_image();
        if browses {
            let scrolled = &mut self.pointer.scrolled;
            if *scrolled * steps < 0.0 {
                *scrolled = 0.0;
            }
            *scrolled += steps;
            if scrolled.abs() >= 1.0 {
                let step = if *scrolled > 0.0 { -1 } else { 1 };
                *scrolled = 0.0;
                self.browse(step);
            }
        } else if let Some(shown) = &mut self.shown {
            shown.view.zoom_by(ZOOM_STEP.powf(steps), anchor);
            self.tell_zoom();
            self.request_redraw();
        }
    }

    fn update_cursor(&self) {
        if let Some(window) = &self.window {
            let grabbing =
                self.pointer.dragging && self.shown.as_ref().is_some_and(|s| s.view.can_pan());
            window.set_cursor(if grabbing {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Default
            });
        }
    }
}
