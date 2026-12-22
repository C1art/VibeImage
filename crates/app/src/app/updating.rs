//! Looks for a newer version now and then, and installs it if the user wants to.

use std::{
    env,
    path::Path,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use update::Update;

use super::App;
use crate::language::tr;
use crate::tf;
use crate::{
    editor::{Close, Editor},
    files::{self, FileResult},
    loader::AppEvent,
    platform,
};

const DAY: u64 = 24 * 60 * 60;
/// Leaves the first moments to the image the user wants to see.
const DELAY: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct UpdateState {
    looked: bool,
    downloading: bool,
    found: Option<(Update, String)>,
}

impl UpdateState {
    /// The version to offer.
    pub fn available(&self) -> Option<&str> {
        let (_, version) = self.found.as_ref().filter(|_| !self.downloading)?;
        Some(version)
    }

    pub fn found(&mut self, update: Update) {
        let version = update.version.to_string();
        self.found = Some((update, version));
    }

    pub fn retry(&mut self) {
        self.downloading = false;
    }
}

impl App {
    pub(super) fn look_for_updates(&mut self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let last = self.library.last_update_check;
        // A time in the future means that the clock was wrong.
        let is_due = last > now || now - last >= DAY;
        let is_wanted = self.library.settings.check_for_updates && !cfg!(debug_assertions);
        if self.update.looked || self.benchmark || !is_wanted || !is_due {
            return;
        }
        self.update.looked = true;
        let proxy = self.proxy.clone();
        self.run_in_background("update-check", move || {
            thread::sleep(DELAY);
            let Ok(current) = env!("CARGO_PKG_VERSION").parse() else {
                return;
            };
            // Being offline is normal and not worth a message.
            if let Ok(update) = update::check(&current) {
                let library = files::update_library(|library| library.last_update_check = now);
                let _ = proxy.send_event(AppEvent::FileTask(library));
                if let Some(update) = update {
                    let _ = proxy.send_event(AppEvent::FileTask(FileResult::UpdateFound(update)));
                }
            }
        });
    }

    pub(super) fn download_update(&mut self) {
        let Some((update, _)) = &self.update.found else {
            return;
        };
        let (update, proxy) = (update.clone(), self.proxy.clone());
        self.update.downloading = true;
        self.notify(tr("Downloading the update…").into());
        self.run_in_background("update-download", move || {
            let folder = env::temp_dir().join("VibeImage");
            let result = match update::download(&update, &folder) {
                Ok(path) => FileResult::UpdateDownloaded(path),
                Err(error) => FileResult::UpdateFailed(error.to_string()),
            };
            let _ = proxy.send_event(AppEvent::FileTask(result));
        });
    }

    pub(super) fn install_update(&mut self, installer: &Path) {
        if self
            .editor
            .as_ref()
            .is_some_and(Editor::has_unsaved_changes)
        {
            self.update.retry();
            self.notify(tr("The update is ready. Close the project first, then update.").into());
            return;
        }
        match platform::run_installer(installer) {
            Ok(()) => self.close_editor(Close::App),
            Err(reason) => {
                self.update.retry();
                self.notify(tf!("Can't install the update: {reason}", reason = reason));
            }
        }
    }

    fn run_in_background(&mut self, name: &str, job: impl FnOnce() + Send + 'static) {
        let thread = thread::Builder::new().name(name.into());
        if let Err(error) = thread.spawn(job) {
            self.update.retry();
            self.notify(tf!("Can't look for updates: {error}", error = error));
        }
    }
}
