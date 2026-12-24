//! The window itself: where it is, its icon, and files that other launches hand over to it.

use std::{path::PathBuf, thread};

use library::{Settings, WindowPlacement};
use style::ColorTheme;
use winit::dpi::{PhysicalPosition, PhysicalSize};

use super::App;
use crate::{
    editor::Close, language, loader::AppEvent, platform, single_instance::Listener,
    ui::BOTTOM_HEIGHT, ui::Controls, ui::STRIP_HEIGHT, ui::TOP_HEIGHT,
};

/// How far a new window is from one that is already there, in pixels.
const CASCADE: i32 = 32;

/// What the window looked like when it was last neither minimized nor in fullscreen.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WindowState {
    placement: Option<WindowPlacement>,
    has_moved: bool,
    is_restored: bool,
}

impl App {
    /// Puts the window back where it was. Only while it is hidden, as it would jump otherwise.
    pub(super) fn restore_window(&mut self) {
        let Some(window) = &self.window else { return };
        if !self.is_library_loaded || self.interface.is_some() || self.window_state.is_restored {
            return;
        }
        self.window_state.is_restored = true;
        let Some(mut placement) = self.library.window else {
            return;
        };
        let occupied = platform::other_windows(window);
        while occupied.contains(&(placement.x, placement.y)) {
            placement.x += CASCADE;
            placement.y += CASCADE;
        }
        // Monitors come and go. The title bar has to stay in reach.
        let title = (placement.x + placement.width as i32 / 2, placement.y + 16);
        let is_reachable = window.available_monitors().any(|monitor| {
            let (corner, size) = (monitor.position(), monitor.size());
            (corner.x..corner.x + size.width as i32).contains(&title.0)
                && (corner.y..corner.y + size.height as i32).contains(&title.1)
        });
        if is_reachable {
            window.set_outer_position(PhysicalPosition::new(placement.x, placement.y));
            let size = PhysicalSize::new(placement.width, placement.height);
            let _ = window.request_inner_size(size);
            self.window_state.placement = Some(placement);
        }
    }

    pub(super) fn show_window(&self) {
        let Some(window) = &self.window else { return };
        if self
            .window_state
            .placement
            .is_some_and(|placement| placement.maximized)
        {
            window.set_maximized(true);
        }
        window.set_visible(true);
    }

    pub(super) const fn on_window_moved(&mut self) {
        self.window_state.has_moved = true;
    }

    /// Called once all events are in, as moving and maximizing are reported one after another.
    pub(super) fn track_window(&mut self) {
        if !std::mem::take(&mut self.window_state.has_moved) || self.interface.is_none() {
            return;
        }
        let Some(window) = &self.window else { return };
        if window.is_minimized() == Some(true) || window.fullscreen().is_some() {
            return;
        }
        if window.is_maximized() {
            if let Some(placement) = &mut self.window_state.placement {
                placement.maximized = true;
            }
        } else if let Ok(PhysicalPosition { x, y }) = window.outer_position() {
            let PhysicalSize { width, height } = window.inner_size();
            self.window_state.placement = Some(WindowPlacement {
                x,
                y,
                width,
                height,
                maximized: false,
            });
        }
    }

    pub(super) fn save_window(&mut self) {
        let placement = self.window_state.placement;
        if !self.benchmark && placement.is_some() && placement != self.library.window {
            self.change_library(move |library| library.window = placement);
        }
    }

    /// Changes settings, which count right away, and saves them.
    pub(super) fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.library.settings.clone();
        change(&mut self.library.settings);
        let after = self.library.settings.clone();
        if before == after {
            return;
        }
        self.apply_settings();
        self.change_library(move |library| library.settings.adopt_changes(&before, &after));
    }

    pub(super) fn apply_settings(&mut self) {
        language::set(self.library.settings.language);
        // The rest can wait until the first image is on screen.
        let Some(interface) = &self.interface else {
            return;
        };
        let accent = self.library.settings.accent;
        interface.set_accent(accent);
        if std::mem::replace(&mut self.icon, accent) != accent {
            self.update_icon(accent);
        }
        if !self.library.settings.single_window {
            self.listener = None;
        } else if self.listener.is_none() {
            let proxy = self.proxy.clone();
            self.listener = Listener::start(move |path| {
                // Fails only while the app is closing.
                let _ = proxy.send_event(AppEvent::HandedOver(path));
            });
        }
    }

    fn update_icon(&self, accent: ColorTheme) {
        if let Some(window) = &self.window {
            platform::set_icon(window, accent);
        }
        // It doesn't matter much if this fails, as only shortcuts keep another color.
        let _ = thread::Builder::new()
            .name("shell-icon".into())
            .spawn(move || platform::set_shell_icon(accent));
    }

    /// Another launch wants this window to show a file, or only to come to the front.
    pub(super) fn on_handed_over(&mut self, path: Option<PathBuf>) {
        if let Some(window) = &self.window {
            window.set_minimized(false);
            window.focus_window();
        }
        let Some(path) = path else { return };
        self.dialog = None;
        match &mut self.editor {
            Some(editor) => {
                if let Some(action) = editor.request_close(Close::Open(path)) {
                    self.run_editor_action(action);
                }
            }
            None => self.open(path),
        }
    }

    pub(super) fn controls(&self) -> Controls {
        if self.is_fullscreen() || self.library.settings.fading_controls {
            Controls::Floating {
                until: self.pointer.moved + crate::ui::REST,
            }
        } else {
            Controls::Docked
        }
    }

    pub(super) fn has_strip(&self) -> bool {
        self.library.settings.filmstrip && self.folder.len() > 1
    }

    /// The part of the window that belongs to the image: its corner and its size.
    pub(super) fn image_area(&self) -> ([f32; 2], [f32; 2]) {
        let Some(window) = &self.window else {
            return ([0.0; 2], [1.0; 2]);
        };
        let size = window.inner_size();
        let (top, bottom) = match self.controls() {
            Controls::Floating { .. } => (0.0, 0.0),
            Controls::Docked => {
                let strip = if self.has_strip() { STRIP_HEIGHT } else { 0.0 };
                (TOP_HEIGHT, BOTTOM_HEIGHT + strip)
            }
        };
        // Whole pixels, or images at 100% would look blurred.
        let [top, bottom] =
            [top, bottom].map(|height| (height * window.scale_factor() as f32).round());
        let width = (size.width as f32).max(1.0);
        let height = (size.height as f32 - top - bottom).max(1.0);
        ([0.0, top], [width, height])
    }
}
