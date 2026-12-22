//! What happens around the file actions: starting them and reacting to their results.

use std::path::PathBuf;

use codec::{Format, LossPolicy, Metadata, Reorientation};

use super::{App, Shown, WELCOME};
use crate::{
    command::Command,
    files::{self, FileResult},
    loader::LoadedImage,
    ui::Dialog,
};

const PASTED_NAME: &str = "Pasted image";

impl Shown {
    fn change(&self) -> Reorientation {
        let (mirrored, turn) = self.view.orientation();
        Reorientation { mirrored, turn }
    }
}

impl App {
    /// Returns whether the command was a file action.
    pub(super) fn run_file_command(&mut self, command: Command) -> bool {
        match command {
            Command::Open => {
                self.loader.run_file_job(files::pick);
                return true;
            }
            Command::Paste => {
                self.loader.run_file_job(|| Some(files::paste()));
                return true;
            }
            Command::ConfirmDialog => {
                self.confirm_dialog();
                return true;
            }
            Command::CancelDialog => {
                self.dialog = None;
                return true;
            }
            Command::SaveOrientation
            | Command::CopyImage
            | Command::CopyPath
            | Command::Rename
            | Command::Delete
            | Command::ShowInFolder => {}
            _ => return false,
        }
        // Everything below needs an image that exists as a file.
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.is_file) else {
            return true;
        };
        let path = shown.path.clone();
        let change = shown.change();
        match command {
            Command::SaveOrientation if shown.view.is_reoriented() => {
                self.save_orientation(path, change, LossPolicy::Refuse);
            }
            Command::CopyImage => self
                .loader
                .run_file_job(move || Some(files::copy_image(&path, change))),
            Command::CopyPath => self
                .loader
                .run_file_job(move || Some(files::copy_path(&path))),
            Command::Rename => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.dialog = Some(Dialog::Rename {
                    name: name.into_owned(),
                    path,
                });
            }
            Command::Delete => self.loader.run_file_job(move || Some(files::delete(path))),
            Command::ShowInFolder => self
                .loader
                .run_file_job(move || files::show_in_folder(&path)),
            _ => {}
        }
        true
    }

    fn save_orientation(&self, path: PathBuf, change: Reorientation, policy: LossPolicy) {
        self.loader
            .run_file_job(move || Some(files::save_orientation(path, change, policy)));
    }

    fn confirm_dialog(&mut self) {
        match self.dialog.take() {
            Some(Dialog::Rename { path, name }) => self
                .loader
                .run_file_job(move || Some(files::rename(path, &name))),
            Some(Dialog::LossyRotation { path, change, .. }) => {
                self.save_orientation(path, change, LossPolicy::Accept);
            }
            None => {}
        }
    }

    pub(super) fn on_file_result(&mut self, result: FileResult) {
        match result {
            FileResult::Picked(path) => self.open(path),
            FileResult::Notice(text) => self.notify(text),
            FileResult::OrientationSaved(path) => {
                self.notify("Rotation saved".into());
                self.preloaded.remove(&path);
                if self.is_current(&path) {
                    self.requested = Some(path.clone());
                    self.loader.load(&path);
                }
            }
            FileResult::OrientationWouldLose {
                path,
                change,
                losses,
            } => {
                self.dialog = Some(Dialog::LossyRotation {
                    path,
                    change,
                    losses,
                });
            }
            FileResult::Renamed { from, to } => {
                self.preloaded.remove(&from);
                if self.is_current(&from) {
                    self.requested = Some(to.clone());
                    if let Some(shown) = &mut self.shown {
                        shown.path.clone_from(&to);
                    }
                    self.update_title();
                }
                self.loader.list_folder(&to);
            }
            FileResult::Deleted(path) => self.on_deleted(&path),
            FileResult::Pasted(pixels) => {
                let gpu = self.loader.gpu();
                self.requested = None;
                self.loader.run_file_job(move || {
                    let image = LoadedImage {
                        gpu: gpu.wait().renderer.upload(&pixels),
                        format: Format::Png,
                        metadata: Metadata::default(),
                        file_size: 0,
                        player: None,
                    };
                    Some(FileResult::PasteReady(Box::new(image)))
                });
            }
            FileResult::PasteReady(image) => {
                self.requested = None;
                self.show(PathBuf::from(PASTED_NAME), *image, false);
            }
        }
    }

    fn on_deleted(&mut self, path: &std::path::Path) {
        self.notify("Moved to the Recycle Bin".into());
        let neighbor = self.folder.neighbor(path, 1).map(ToOwned::to_owned);
        self.preloaded.remove(path);
        let was_current = self.is_current(path);
        self.folder.remove(path);
        if !was_current {
            return;
        }
        self.shown = None;
        match neighbor {
            Some(neighbor) => self.open(neighbor),
            None => {
                self.requested = None;
                self.message = Some(WELCOME.to_owned());
                self.update_title();
            }
        }
    }

    fn is_current(&self, path: &std::path::Path) -> bool {
        self.requested.as_deref() == Some(path)
    }
}
