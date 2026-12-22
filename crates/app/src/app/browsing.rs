//! Looking at more than one image: gallery, filmstrip, slideshow and batch conversion.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use super::App;
use crate::language::tr;
use crate::tf;
use crate::{
    command::Command,
    convert::{self, ConvertSettings, Progress},
    files,
    folder::Folder,
    loader::AppEvent,
    ui::{Dialog, Gallery},
};

pub(super) const SLIDE_DURATION: Duration = Duration::from_secs(5);

/// A running batch conversion.
pub(super) struct Conversion {
    pub progress: Option<Progress>,
    cancelled: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Conversion {
    /// Stops after the images that are being written right now.
    pub(super) fn finish(self) {
        self.cancelled.store(true, Ordering::Relaxed);
        // A panic there has already been reported.
        let _ = self.thread.join();
    }

    /// Done and total images.
    pub(super) fn state(&self) -> (usize, usize) {
        self.progress
            .as_ref()
            .map_or((0, 1), |progress| (progress.done, progress.total))
    }
}

impl App {
    /// Returns whether the command was about browsing.
    pub(super) fn run_browsing_command(&mut self, command: Command) -> bool {
        match command {
            Command::ToggleGallery => self.toggle_gallery(),
            Command::ToggleFilmstrip => {
                let show = !self.library.settings.filmstrip;
                self.library.settings.filmstrip = show;
                self.change_library(move |library| library.settings.filmstrip = show);
            }
            Command::OpenAt(index) => {
                if let Some(path) = self.folder.get(index).map(Path::to_owned) {
                    self.gallery = None;
                    self.open(path);
                    self.update_title();
                }
            }
            Command::Convert => {
                let files = self.files_to_convert();
                if self.conversion.is_some() {
                    self.notify(tr("Another conversion is still running").into());
                } else if !files.is_empty() {
                    self.dialog = Some(Dialog::Convert {
                        files,
                        settings: ConvertSettings::default(),
                    });
                }
            }
            Command::CancelConversion => {
                if let Some(conversion) = self.conversion.take() {
                    conversion.cancelled.store(true, Ordering::Relaxed);
                    self.notify(tr("Conversion stopped").into());
                }
            }
            Command::ToggleSlideshow => self.toggle_slideshow(),
            _ => return false,
        }
        true
    }

    fn toggle_gallery(&mut self) {
        if self.gallery.is_some() {
            // Without an image, there would be nothing else to look at.
            if self.shown.is_some() || self.message.is_some() {
                self.gallery = None;
            }
        } else if self.folder.len() > 0 {
            let current = self
                .shown
                .as_ref()
                .and_then(|shown| self.folder.position(&shown.path));
            self.gallery = Some(Gallery::new(current.unwrap_or(0)));
            self.slideshow = None;
        }
        self.pointer.dragging = false;
    }

    pub(super) fn open_folder(&mut self, folder: Folder) {
        self.folder = folder;
        self.requested = None;
        self.shown = None;
        self.message = None;
        self.gallery = Some(Gallery::new(0));
        self.update_title();
    }

    pub(super) fn on_gallery_key(&mut self, event: &KeyEvent) {
        let count = self.folder.len();
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let page = 4;
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::ArrowLeft) => gallery.move_cursor(-1, 0, count),
            Key::Named(NamedKey::ArrowRight) => gallery.move_cursor(1, 0, count),
            Key::Named(NamedKey::ArrowUp) => gallery.move_cursor(0, -1, count),
            Key::Named(NamedKey::ArrowDown) => gallery.move_cursor(0, 1, count),
            Key::Named(NamedKey::PageUp) => gallery.move_cursor(0, -page, count),
            Key::Named(NamedKey::PageDown) => gallery.move_cursor(0, page, count),
            Key::Named(NamedKey::Space) => gallery.toggle_selected(gallery.cursor),
            Key::Named(NamedKey::Enter) => {
                let cursor = gallery.cursor;
                self.run(Command::OpenAt(cursor));
            }
            Key::Named(NamedKey::Escape) | Key::Character("g" | "G") => self.toggle_gallery(),
            Key::Character("a" | "A") if self.modifiers.control_key() => {
                gallery.selected = (0..count).collect();
            }
            Key::Character("o" | "O") if self.modifiers.control_key() => self.run(Command::Open),
            _ => {}
        }
        self.request_redraw();
    }

    /// The selection in the gallery, everything in it, or the current image.
    fn files_to_convert(&self) -> Vec<PathBuf> {
        match &self.gallery {
            Some(gallery) if gallery.selected.is_empty() => (0..self.folder.len())
                .filter_map(|i| self.folder.get(i))
                .map(Path::to_owned)
                .collect(),
            Some(gallery) => gallery
                .selected
                .iter()
                .filter_map(|index| self.folder.get(*index))
                .map(Path::to_owned)
                .collect(),
            None => self
                .shown
                .iter()
                .filter(|shown| shown.is_file)
                .map(|shown| shown.path.clone())
                .collect(),
        }
    }

    pub(super) fn start_conversion(&mut self, files: Vec<PathBuf>, settings: ConvertSettings) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let proxy = self.proxy.clone();
        let report = {
            let cancelled = Arc::clone(&cancelled);
            move |progress| {
                // A stopped conversion must not be mistaken for the next one.
                if !cancelled.load(Ordering::Relaxed) {
                    let _ = proxy.send_event(AppEvent::Converted(progress));
                }
            }
        };
        match convert::start(files, settings, Arc::clone(&cancelled), report) {
            Ok(thread) => {
                self.conversion = Some(Conversion {
                    progress: None,
                    cancelled,
                    thread,
                });
            }
            Err(error) => self.notify(tf!("Can't convert: {error}", error = error)),
        }
    }

    pub(super) fn on_converted(&mut self, progress: Progress) {
        let Some(conversion) = &mut self.conversion else {
            return;
        };
        if progress.done < progress.total {
            conversion.progress = Some(progress);
            return;
        }
        self.conversion = None;
        let folder = files::stem(&progress.folder);
        if progress.failed.is_empty() {
            self.notify(tf!(
                "{count} saved in {folder}",
                count = progress.total,
                folder = folder
            ));
        } else {
            self.dialog = Some(Dialog::ConvertFailures {
                saved: progress.total - progress.failed.len(),
                failed: progress.failed,
            });
        }
    }

    fn toggle_slideshow(&mut self) {
        let start = self.slideshow.is_none() && self.folder.len() > 1 && self.shown.is_some();
        self.slideshow = start.then(|| Instant::now() + SLIDE_DURATION);
        self.set_fullscreen(start);
    }

    pub(super) fn advance_slideshow(&mut self) {
        if self.slideshow.is_some_and(|next| next <= Instant::now()) {
            self.slideshow = Some(Instant::now() + SLIDE_DURATION);
            // A slow image gets its time once it is there. One that can't be opened leaves a message.
            let is_loaded = self.shown.as_ref().map(|shown| &shown.path) == self.requested.as_ref();
            if is_loaded || self.message.is_some() {
                self.browse(1);
            }
        }
    }
}
