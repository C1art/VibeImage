//! Looks for a newer version at every start, and installs it if the user wants to.

use std::{
    env, io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use style::UpdateCard;
use update::{Update, UpdateError};

use super::App;
use crate::language::tr;
use crate::tf;
use crate::{
    command::Command,
    editor::{Close, Editor},
    files::{self, FileResult},
    loader::AppEvent,
    platform,
    ui::UpdateCheck,
};

/// Leaves the first moments to the image the user wants to see.
const DELAY: Duration = Duration::from_secs(1);
const RELEASES: &str = "https://github.com/C1art/VibeImage/releases";
const MEGABYTE: f64 = 1e6;

#[derive(Debug, Default)]
pub struct UpdateState {
    looked: bool,
    is_checking: bool,
    /// How the last check that the user asked for went.
    result: Option<String>,
    offer: Option<Offer>,
}

#[derive(Debug)]
struct Offer {
    update: Update,
    title: String,
    problem: Option<String>,
    download: Option<Download>,
}

#[derive(Debug)]
struct Download {
    cancelled: Arc<AtomicBool>,
    share: f32,
    text: String,
}

impl Download {
    fn on_progress(&mut self, bytes: u64, total: u64) {
        self.share = bytes as f32 / total.max(1) as f32;
        self.text = tf!(
            "{done} of {size} MB",
            done = format!("{:.1}", bytes as f64 / MEGABYTE),
            size = format!("{:.1}", total as f64 / MEGABYTE)
        );
    }
}

impl UpdateState {
    pub fn card(&self) -> Option<UpdateCard<'_>> {
        let offer = self.offer.as_ref()?;
        Some(UpdateCard {
            title: &offer.title,
            subtitle: tr("VibeImage closes while it is installed."),
            notes_title: tr("What's new"),
            notes: &offer.update.notes,
            problem: offer.problem.as_deref(),
            download: offer
                .download
                .as_ref()
                .map(|download| (download.share, download.text.as_str())),
            update: tr("Update"),
            later: tr("Ask later"),
            skip: tr("Skip this version"),
            cancel: tr("Cancel"),
        })
    }

    pub fn check(&self) -> UpdateCheck<'_> {
        UpdateCheck {
            is_running: self.is_checking,
            result: self.result.as_deref(),
        }
    }

    fn fail(&mut self, problem: String) {
        if let Some(offer) = &mut self.offer {
            offer.download = None;
            offer.problem = Some(problem);
        }
    }
}

impl App {
    /// Returns whether the command was about updates.
    pub(super) fn run_update_command(&mut self, command: Command) -> bool {
        match command {
            Command::CheckForUpdates => self.check_for_updates(true),
            Command::InstallUpdate => self.download_update(),
            Command::PostponeUpdate => self.update.offer = None,
            Command::SkipUpdate => {
                if let Some(offer) = self.update.offer.take() {
                    let version = offer.update.version.to_string();
                    self.change_settings(|settings| settings.skipped_version = Some(version));
                }
            }
            Command::CancelUpdate => {
                let download = self.update.offer.as_ref();
                if let Some(download) = download.and_then(|offer| offer.download.as_ref()) {
                    download.cancelled.store(true, Ordering::Relaxed);
                }
            }
            Command::ShowReleases => self.loader.run_file_job(|| files::open_url(RELEASES)),
            _ => return false,
        }
        true
    }

    pub(super) fn look_for_updates(&mut self) {
        let is_wanted = self.library.settings.check_for_updates && !cfg!(debug_assertions);
        if !self.update.looked && !self.benchmark && is_wanted {
            self.update.looked = true;
            self.check_for_updates(false);
        }
    }

    fn check_for_updates(&mut self, is_asked: bool) {
        if self.update.is_checking {
            return;
        }
        let proxy = self.proxy.clone();
        let started = spawn("update-check", move || {
            if !is_asked {
                thread::sleep(DELAY);
            }
            let result = env!("CARGO_PKG_VERSION")
                .parse()
                .map_err(|_| String::new())
                .and_then(|current| update::check(&current).map_err(|error| error.to_string()));
            let result = FileResult::UpdateChecked { is_asked, result };
            let _ = proxy.send_event(AppEvent::FileTask(result));
        });
        // Being offline is normal and not worth a message, unless the user has asked.
        self.update.is_checking = is_asked && started.is_ok();
        self.update.result = started
            .err()
            .filter(|_| is_asked)
            .map(|error| tf!("Can't look for updates: {error}", error = error));
    }

    pub(super) fn on_update_checked(
        &mut self,
        is_asked: bool,
        result: Result<Option<Update>, String>,
    ) {
        if is_asked {
            self.update.is_checking = false;
            self.update.result = match &result {
                Ok(Some(_)) => None,
                Ok(None) => Some(tr("You have the latest version").into()),
                Err(error) => Some(tf!("Can't look for updates: {error}", error = error)),
            };
        }
        let Ok(Some(update)) = result else { return };
        let version = update.version.to_string();
        let is_skipped = self.library.settings.skipped_version.as_ref() == Some(&version);
        let is_downloading = self
            .update
            .offer
            .as_ref()
            .is_some_and(|offer| offer.download.is_some());
        if (is_asked || !is_skipped) && !is_downloading {
            self.update.offer = Some(Offer {
                update,
                title: tf!("VibeImage {version} is available", version = version),
                problem: None,
                download: None,
            });
        }
    }

    fn download_update(&mut self) {
        let has_unsaved_changes = self.has_unsaved_changes();
        let Some(offer) = &mut self.update.offer else {
            return;
        };
        if has_unsaved_changes {
            offer.problem = Some(tr("Save or close the current project first").into());
            return;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut download = Download {
            cancelled: Arc::clone(&cancelled),
            share: 0.0,
            text: String::new(),
        };
        download.on_progress(0, offer.update.size);
        offer.download = Some(download);
        offer.problem = None;
        let (update, proxy) = (offer.update.clone(), self.proxy.clone());
        let started = spawn("update-download", move || {
            // Fails only while the app is closing.
            let report = |result| {
                let _ = proxy.send_event(AppEvent::FileTask(result));
            };
            let folder = env::temp_dir().join("VibeImage");
            let mut reported = 0;
            let result = update::download(&update, &folder, |bytes| {
                // It starts over if going on after an interruption isn't possible.
                if bytes.abs_diff(reported) >= update.size / 100 {
                    reported = bytes;
                    report(FileResult::UpdateProgress(bytes));
                }
                !cancelled.load(Ordering::Relaxed)
            });
            report(match result {
                Ok(path) => FileResult::UpdateDownloaded(path),
                Err(UpdateError::Cancelled) => FileResult::UpdateCancelled,
                Err(error) => FileResult::UpdateFailed(error.to_string()),
            });
        });
        if let Err(error) = started {
            self.on_update_failed(&error.to_string());
        }
    }

    pub(super) fn on_update_progress(&mut self, bytes: u64) {
        if let Some(offer) = &mut self.update.offer
            && let Some(download) = &mut offer.download
        {
            download.on_progress(bytes, offer.update.size);
        }
    }

    pub(super) fn on_update_cancelled(&mut self) {
        if let Some(offer) = &mut self.update.offer {
            offer.download = None;
        }
    }

    pub(super) fn on_update_failed(&mut self, reason: &str) {
        let problem = tf!("Can't download the update: {reason}", reason = reason);
        self.update.fail(problem);
    }

    pub(super) fn install_update(&mut self, installer: &Path) {
        if self.has_unsaved_changes() {
            let problem = tr("Save or close the current project first");
            self.update.fail(problem.into());
            return;
        }
        match platform::run_installer(installer) {
            Ok(()) => self.close_editor(Close::App),
            Err(reason) => {
                let problem = tf!("Can't install the update: {reason}", reason = reason);
                self.update.fail(problem);
            }
        }
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(Editor::has_unsaved_changes)
    }
}

fn spawn(name: &str, job: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let thread = thread::Builder::new().name(name.into());
    thread.spawn(job).map(drop)
}
