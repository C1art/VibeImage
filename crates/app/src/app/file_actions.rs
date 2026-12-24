//! What happens around the file actions: starting them and reacting to their results.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use codec::{Format, LossPolicy, Metadata, Reorientation};
use library::Library;
use pixels::Size;

use super::{App, Shown};
use crate::language::{key, tr};
use crate::tf;
use crate::{
    command::Command,
    files::{self, FileResult},
    loader::LoadedImage,
    ui::Dialog,
};

const PASTED_NAME: &str = key("Pasted image");

impl Shown {
    pub(super) fn change(&self) -> Reorientation {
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
            Command::OpenRecent(index) => {
                let path = self.library.recent.iter().nth(index).map(Path::to_owned);
                if let Some(path) = path {
                    self.open(path);
                }
                return true;
            }
            Command::ClearRecent => {
                self.change_library(|library| library.recent.clear());
                return true;
            }
            Command::Edit => {
                self.edit_shown(false);
                return true;
            }
            Command::RemoveBackground => {
                self.edit_shown(true);
                return true;
            }
            Command::NewCanvas => {
                self.dialog = Some(Dialog::NewCanvas {
                    size: Size::new(1920, 1080),
                    transparent: false,
                });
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
            | Command::Print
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
            Command::Print => {
                self.notify(tr("Preparing to print…").into());
                self.loader
                    .run_file_job(move || files::print(&path, change));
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
            Some(Dialog::NewCanvas { size, transparent }) => {
                self.create_canvas(size, transparent);
            }
            Some(Dialog::Convert { files, settings }) => self.start_conversion(files, settings),
            Some(Dialog::ConvertFailures { .. }) => {}
            None => {}
        }
    }

    pub(super) fn change_library(&mut self, change: impl FnOnce(&mut Library) + Send + 'static) {
        self.pending_changes += 1;
        self.loader
            .run_file_job(move || Some(files::update_library(change)));
    }

    pub(super) fn remember(&mut self, path: &Path) {
        // Relative paths would mean something else the next time the app starts.
        if let Ok(path) = std::path::absolute(path) {
            self.change_library(move |library| library.recent.add(&path));
        }
    }

    pub(super) fn on_file_result(&mut self, result: FileResult) {
        match result {
            FileResult::Picked(path) => self.open_or_add(path),
            FileResult::Notice(text) => self.notify(text),
            FileResult::OrientationSaved(path) => {
                self.notify(tr("Rotation saved").into());
                self.on_file_changed(&path);
            }
            FileResult::Exported(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notify(tf!("Exported {name}", name = name));
                self.on_file_changed(&path);
                // It may be a new image in the folder being viewed.
                if let Some(current) = &self.requested {
                    self.loader.list_folder(current);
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
                let is_current = self.is_current(&from);
                let renamed = to.clone();
                self.change_library(move |library| {
                    library.recent.remove(&from);
                    library.recent.add(&renamed);
                });
                if is_current {
                    self.requested = Some(to.clone());
                    if let Some(shown) = &mut self.shown {
                        shown.path.clone_from(&to);
                    }
                    self.update_title();
                }
                self.loader.list_folder(&to);
            }
            FileResult::Deleted(path) => self.on_deleted(&path),
            FileResult::Pasted(pixels) if self.editor.is_some() => {
                self.add_to_editor(tr(PASTED_NAME), Arc::new(pixels));
            }
            FileResult::Pasted(pixels) => {
                let gpu = self.loader.gpu();
                self.requested = None;
                self.loader.run_file_job(move || {
                    let image = LoadedImage {
                        gpu: gpu.wait().renderer.upload(&pixels),
                        format: Format::Png,
                        metadata: Metadata::default(),
                        file_size: 0,
                        modified: None,
                        player: None,
                        pixels: Some(Arc::new(pixels)),
                    };
                    Some(FileResult::PasteReady(Box::new(image)))
                });
            }
            FileResult::LibraryLoaded(library) => {
                self.library = library;
                self.is_library_loaded = true;
                self.restore_window();
                self.apply_settings();
                self.look_for_updates();
            }
            FileResult::LibraryChanged(library) => {
                self.pending_changes = self.pending_changes.saturating_sub(1);
                if self.pending_changes == 0 {
                    self.library = library;
                    self.apply_settings();
                }
            }
            FileResult::LibraryNotSaved(reason) => {
                self.pending_changes = self.pending_changes.saturating_sub(1);
                self.notify(tf!("Can't save the settings: {error}", error = reason));
            }
            FileResult::UpdateChecked { is_asked, result } => {
                self.on_update_checked(is_asked, result);
            }
            FileResult::UpdateProgress(bytes) => self.on_update_progress(bytes),
            FileResult::UpdateCancelled => self.on_update_cancelled(),
            FileResult::UpdateDownloaded(path) => self.install_update(&path),
            FileResult::UpdateFailed(reason) => self.on_update_failed(&reason),
            FileResult::EditorReady(source) => self.start_editor(*source),
            FileResult::LayerReady { name, image } => self.add_to_editor(&name, image),
            FileResult::BackgroundReady {
                session,
                layer,
                name,
                image,
            } => {
                let is_same = session == self.editor_session;
                if let Some(editor) = self.editor.as_mut().filter(|_| is_same) {
                    editor.add_background_image(layer, &name, image);
                }
            }
            FileResult::ProjectSaved {
                session,
                path,
                document,
                close,
            } => self.on_project_saved(session, path, *document, close),
            FileResult::Merged { before, ids, image } => {
                if let Some(editor) = &mut self.editor {
                    editor.finish_merge(&before, &ids, image);
                }
            }
            FileResult::PasteReady(image) => {
                self.requested = None;
                self.show(PathBuf::from(tr(PASTED_NAME)), *image, false);
            }
        }
    }

    pub(super) fn on_file_changed(&mut self, path: &Path) {
        self.preloaded.remove(path);
        self.thumbnails.forget(path);
        if self.is_current(path) {
            self.loader.load(path);
        }
    }

    pub(super) fn forget_recent(&mut self, path: &Path) {
        let path = path.to_owned();
        self.change_library(move |library| library.recent.remove(&path));
    }

    fn on_deleted(&mut self, path: &Path) {
        self.notify(tr("Moved to the Recycle Bin").into());
        let neighbor = self.folder.neighbor(path, 1).map(ToOwned::to_owned);
        self.preloaded.remove(path);
        self.forget_recent(path);
        let was_current = self.is_current(path);
        self.folder.remove(path);
        if !was_current {
            return;
        }
        self.shown = None;
        match neighbor {
            Some(neighbor) => self.open(neighbor),
            None => self.close_file(),
        }
    }

    fn is_current(&self, path: &Path) -> bool {
        self.requested.as_deref() == Some(path)
    }
}
