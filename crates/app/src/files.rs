//! File and clipboard actions. All of them can be slow, so they run on the file worker.

use std::{
    borrow::Cow,
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
};

use arboard::{Clipboard, ImageData};
use codec::{LossPolicy, ReorientOutcome, Reorientation};
use library::{Library, LibraryError};
use pixels::{PixelBuffer, Size};

use crate::{loader::LoadedImage, platform};

#[derive(Debug)]
pub enum FileResult {
    Picked(PathBuf),
    Renamed {
        from: PathBuf,
        to: PathBuf,
    },
    Deleted(PathBuf),
    OrientationSaved(PathBuf),
    OrientationWouldLose {
        path: PathBuf,
        change: Reorientation,
        losses: Vec<&'static str>,
    },
    Pasted(PixelBuffer),
    PasteReady(Box<LoadedImage>),
    LibraryChanged(Library),
    /// Something worth telling the user.
    Notice(String),
}

pub fn load_library() -> FileResult {
    // A damaged or missing library shouldn't bother anyone who just wants to see an image.
    let library = library::data_folder().and_then(|folder| Library::load(&folder));
    FileResult::LibraryChanged(library.unwrap_or_default())
}

/// Changes the stored library, keeping what other windows have saved in the meantime.
pub fn update_library(change: impl FnOnce(&mut Library)) -> FileResult {
    let update = || -> Result<Library, LibraryError> {
        let folder = library::data_folder()?;
        let mut library = Library::load(&folder).unwrap_or_default();
        change(&mut library);
        library.save(&folder)?;
        Ok(library)
    };
    match update() {
        Ok(library) => FileResult::LibraryChanged(library),
        Err(error) => FileResult::Notice(format!("Can't save the settings: {error}")),
    }
}

pub fn pick() -> Option<FileResult> {
    platform::pick_image().map(FileResult::Picked)
}

pub fn save_orientation(path: PathBuf, change: Reorientation, policy: LossPolicy) -> FileResult {
    match codec::reorient_file(&path, change, policy) {
        Ok(ReorientOutcome::Saved) => FileResult::OrientationSaved(path),
        Ok(ReorientOutcome::WouldLose(losses)) => FileResult::OrientationWouldLose {
            path,
            change,
            losses,
        },
        Err(error) => FileResult::Notice(format!("Can't save the rotation: {error}")),
    }
}

pub fn rename(from: PathBuf, name: &str) -> FileResult {
    match try_rename(&from, name) {
        Ok(to) => FileResult::Renamed { from, to },
        Err(reason) => FileResult::Notice(format!("Can't rename: {reason}")),
    }
}

fn try_rename(from: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("the name is empty or contains characters that aren't allowed".into());
    }
    let to = from.with_file_name(name);
    // Changing only upper and lower case refers to the same file on Windows.
    let same_file = from
        .file_name()
        .is_some_and(|old| old.to_string_lossy().to_lowercase() == name.to_lowercase());
    if !same_file && to.exists() {
        return Err(format!("{name} already exists"));
    }
    fs::rename(from, &to).map_err(|error| error.to_string())?;
    Ok(to)
}

pub fn delete(path: PathBuf) -> FileResult {
    match platform::move_to_recycle_bin(&path) {
        Ok(()) => FileResult::Deleted(path),
        Err(reason) => FileResult::Notice(format!("Can't delete: {reason}")),
    }
}

pub fn show_in_folder(path: &Path) -> Option<FileResult> {
    platform::show_in_folder(path)
        .err()
        .map(|reason| FileResult::Notice(format!("Can't show the file: {reason}")))
}

pub fn copy_image(path: &Path, change: Reorientation) -> FileResult {
    let copied = codec::decode_file(path)
        .map_err(|error| error.to_string())
        .and_then(|decoded| {
            let image = change.apply(&decoded.pixels);
            with_clipboard(|clipboard| {
                clipboard.set_image(ImageData {
                    width: image.size().width as usize,
                    height: image.size().height as usize,
                    bytes: Cow::Owned(image.into_bytes()),
                })
            })
        });
    FileResult::Notice(match copied {
        Ok(()) => "Image copied".into(),
        Err(reason) => format!("Can't copy the image: {reason}"),
    })
}

pub fn copy_path(path: &Path) -> FileResult {
    let text = path.to_string_lossy().into_owned();
    FileResult::Notice(match with_clipboard(|clipboard| clipboard.set_text(text)) {
        Ok(()) => "Path copied".into(),
        Err(reason) => format!("Can't copy the path: {reason}"),
    })
}

/// Opens a copied image file, or else copied pixels.
pub fn paste() -> FileResult {
    if let Ok(files) = with_clipboard(|clipboard| clipboard.get().file_list())
        && let Some(path) = files.into_iter().next()
    {
        return FileResult::Picked(path);
    }
    with_clipboard(Clipboard::get_image)
        .ok()
        .and_then(|image| {
            let size = Size::new(image.width.try_into().ok()?, image.height.try_into().ok()?);
            PixelBuffer::from_rgba(size, image.bytes.into_owned()).ok()
        })
        .filter(|image| !image.size().is_empty())
        .map_or_else(
            || FileResult::Notice("There is no image to paste".into()),
            FileResult::Pasted,
        )
}

fn with_clipboard<T>(
    action: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, String> {
    thread_local! {
        // Kept open because on X11 the content disappears together with its owner.
        static CLIPBOARD: RefCell<Option<Clipboard>> = const { RefCell::new(None) };
    }
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(Clipboard::new().map_err(|error| error.to_string())?);
        }
        let clipboard = slot.as_mut().ok_or("the clipboard is unavailable")?;
        action(clipboard).map_err(|error| error.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_never_replaces_another_file_or_leaves_the_folder() {
        let folder = std::env::temp_dir().join(format!("vibeimage-rename-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (a, b) = (folder.join("a.png"), folder.join("b.png"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();

        assert!(try_rename(&a, "b.png").is_err());
        assert!(try_rename(&a, "../c.png").is_err());
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert_eq!(try_rename(&a, "A.png").unwrap(), folder.join("A.png"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
