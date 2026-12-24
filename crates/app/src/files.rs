//! File and clipboard actions. All of them can be slow, so they run on the file worker.

use std::{
    borrow::Cow,
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use arboard::{Clipboard, ImageData};
use codec::{EncodeOptions, LossPolicy, Metadata, ReorientOutcome, Reorientation};
use compose::Composer;
use document::{Document, LayerId, PROJECT_EXTENSION};
use library::{Library, LibraryError};
use pixels::{PixelBuffer, QuarterTurn, Size};
use update::Update;

use crate::language::tr;
use crate::tf;
use crate::{
    editor::{Close, EditorSource, ExportSettings},
    loader::LoadedImage,
    platform,
};

#[derive(Debug)]
pub enum FileResult {
    Picked(PathBuf),
    Renamed {
        from: PathBuf,
        to: PathBuf,
    },
    Deleted(PathBuf),
    OrientationSaved(PathBuf),
    Exported(PathBuf),
    OrientationWouldLose {
        path: PathBuf,
        change: Reorientation,
        losses: Vec<&'static str>,
    },
    Pasted(PixelBuffer),
    PasteReady(Box<LoadedImage>),
    LibraryLoaded(Library),
    /// A change was saved.
    LibraryChanged(Library),
    LibraryNotSaved(String),
    EditorReady(Box<EditorSource>),
    /// An image to add to the open editor.
    LayerReady {
        name: String,
        image: Arc<PixelBuffer>,
    },
    /// An image to put behind a layer of the open editor.
    BackgroundReady {
        session: u64,
        layer: LayerId,
        name: String,
        image: Arc<PixelBuffer>,
    },
    ProjectSaved {
        /// The editor that asked for it.
        session: u64,
        path: PathBuf,
        document: Box<Document>,
        close: Option<Close>,
    },
    Merged {
        before: Box<Document>,
        ids: Vec<LayerId>,
        image: Arc<PixelBuffer>,
    },
    UpdateChecked {
        /// By the user, instead of at the start.
        is_asked: bool,
        result: Result<Option<Update>, String>,
    },
    /// How many bytes have arrived.
    UpdateProgress(u64),
    UpdateCancelled,
    UpdateDownloaded(PathBuf),
    UpdateFailed(String),
    /// Something worth telling the user.
    Notice(String),
}

pub fn load_library() -> FileResult {
    // A damaged or missing library shouldn't bother anyone who just wants to see an image.
    let library = library::data_folder().and_then(|folder| Library::load(&folder));
    FileResult::LibraryLoaded(library.unwrap_or_default())
}

/// Starts fresh if the library is damaged, but not if it only can't be read right now, because
/// another window is writing it for example. Saving would then replace everything in it.
fn load_for_change(folder: &Path) -> Result<Library, LibraryError> {
    let mut attempts = 5;
    loop {
        match Library::load(folder) {
            Err(LibraryError::Io(_)) if attempts > 1 => {
                attempts -= 1;
                thread::sleep(Duration::from_millis(50));
            }
            Err(LibraryError::Io(error)) => return Err(error.into()),
            library => return Ok(library.unwrap_or_default()),
        }
    }
}

/// Changes the stored library, keeping what other windows have saved in the meantime.
pub fn update_library(change: impl FnOnce(&mut Library)) -> FileResult {
    let update = || -> Result<Library, LibraryError> {
        let folder = library::data_folder()?;
        let mut library = load_for_change(&folder)?;
        change(&mut library);
        library.save(&folder)?;
        Ok(library)
    };
    match update() {
        Ok(library) => FileResult::LibraryChanged(library),
        Err(error) => FileResult::LibraryNotSaved(error.to_string()),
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
        Err(error) => FileResult::Notice(tf!("Can't save the rotation: {error}", error = error)),
    }
}

pub fn rename(from: PathBuf, name: &str) -> FileResult {
    match try_rename(&from, name) {
        Ok(to) => FileResult::Renamed { from, to },
        Err(reason) => FileResult::Notice(tf!("Can't rename: {reason}", reason = reason)),
    }
}

fn try_rename(from: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(tr("the name is empty or contains characters that aren't allowed").into());
    }
    let to = from.with_file_name(name);
    // Changing only upper and lower case refers to the same file on Windows.
    let same_file = from
        .file_name()
        .is_some_and(|old| old.to_string_lossy().to_lowercase() == name.to_lowercase());
    if !same_file && to.exists() {
        return Err(tf!("{name} already exists", name = name));
    }
    fs::rename(from, &to).map_err(|error| error.to_string())?;
    Ok(to)
}

pub fn delete(path: PathBuf) -> FileResult {
    match platform::move_to_recycle_bin(&path) {
        Ok(()) => FileResult::Deleted(path),
        Err(reason) => FileResult::Notice(tf!("Can't delete: {reason}", reason = reason)),
    }
}

/// Hands a copy to the print dialog of Windows, as seen on screen.
pub fn print(path: &Path, change: Reorientation) -> Option<FileResult> {
    let print = || -> Result<(), String> {
        let image = codec::decode_file(path).map_err(|error| error.to_string())?;
        let options = EncodeOptions::new(codec::Format::Png);
        let bytes = codec::encode(&change.apply(&image.pixels), &Metadata::default(), options)
            .map_err(|error| error.to_string())?;
        // The dialog reads the file later, so it stays there until the next time.
        let folder = std::env::temp_dir().join("VibeImage print");
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let copy = folder.join(format!("{}.png", stem(path)));
        fs::write(&copy, bytes).map_err(|error| error.to_string())?;
        platform::print(&copy)
    };
    print()
        .err()
        .map(|reason| FileResult::Notice(tf!("Can't print: {reason}", reason = reason)))
}

pub fn show_in_folder(path: &Path) -> Option<FileResult> {
    platform::show_in_folder(path)
        .err()
        .map(|reason| FileResult::Notice(tf!("Can't show the file: {reason}", reason = reason)))
}

pub fn open_url(url: &str) -> Option<FileResult> {
    platform::open_url(url)
        .err()
        .map(|reason| FileResult::Notice(tf!("Can't open the link: {reason}", reason = reason)))
}

pub fn copy_image(path: &Path, change: Reorientation) -> FileResult {
    let copied = codec::decode_file(path)
        .map_err(|error| error.to_string())
        .and_then(|decoded| copy_pixels(change.apply(&decoded.pixels)));
    copy_notice(copied)
}

pub fn copy_pixels(image: PixelBuffer) -> Result<(), String> {
    with_clipboard(|clipboard| {
        clipboard.set_image(ImageData {
            width: image.size().width as usize,
            height: image.size().height as usize,
            bytes: Cow::Owned(image.into_bytes()),
        })
    })
}

pub fn copy_notice(copied: Result<(), String>) -> FileResult {
    FileResult::Notice(match copied {
        Ok(()) => tr("Image copied").into(),
        Err(reason) => tf!("Can't copy the image: {reason}", reason = reason),
    })
}

pub fn copy_path(path: &Path) -> FileResult {
    let text = path.to_string_lossy().into_owned();
    FileResult::Notice(match with_clipboard(|clipboard| clipboard.set_text(text)) {
        Ok(()) => tr("Path copied").into(),
        Err(reason) => tf!("Can't copy the path: {reason}", reason = reason),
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
            || FileResult::Notice(tr("There is no image to paste").into()),
            FileResult::Pasted,
        )
}

pub fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(PROJECT_EXTENSION))
}

pub fn open_project(path: PathBuf) -> FileResult {
    let document = codec::read_file(&path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| document::read_project(&bytes).map_err(|error| error.to_string()));
    match document {
        Ok(document) => FileResult::EditorReady(Box::new(EditorSource {
            name: stem(&path),
            document,
            project_path: Some(path),
            metadata: Metadata::default(),
            removes_background: false,
        })),
        Err(reason) => FileResult::Notice(tf!("Can't open the project: {reason}", reason = reason)),
    }
}

/// `pasted` replaces the file for images that don't have one.
pub fn open_in_editor(
    path: &Path,
    change: Reorientation,
    pasted: Option<Arc<PixelBuffer>>,
    removes_background: bool,
) -> FileResult {
    let image = match pasted {
        Some(pixels) => Ok((pixels, Metadata::default())),
        None => codec::decode_file(path).map(|image| (Arc::new(image.pixels), image.metadata)),
    };
    match image {
        Ok((pixels, metadata)) => {
            let is_unchanged = !change.mirrored && change.turn == QuarterTurn::None;
            let pixels = if is_unchanged {
                pixels
            } else {
                Arc::new(change.apply(&pixels))
            };
            let name = stem(path);
            FileResult::EditorReady(Box::new(EditorSource {
                document: Document::from_image(&name, pixels),
                name,
                project_path: None,
                metadata,
                removes_background,
            }))
        }
        Err(error) => FileResult::Notice(tf!("Can't edit this image: {error}", error = error)),
    }
}

pub fn open_layer(path: &Path) -> FileResult {
    match codec::decode_file(path) {
        Ok(image) => FileResult::LayerReady {
            name: stem(path),
            image: Arc::new(image.pixels),
        },
        Err(error) => FileResult::Notice(tf!("Can't add this image: {error}", error = error)),
    }
}

/// Asks for an image to put behind `layer`. `None` if the user cancels.
pub fn pick_background(session: u64, layer: LayerId) -> Option<FileResult> {
    let path = platform::pick_image()?;
    Some(match open_layer(&path) {
        FileResult::LayerReady { name, image } => FileResult::BackgroundReady {
            session,
            layer,
            name,
            image,
        },
        problem => problem,
    })
}

/// Asks for a path unless there is one already. `None` if the user cancels.
pub fn save_project(
    session: u64,
    path: Option<PathBuf>,
    name: &str,
    document: Document,
    close: Option<Close>,
) -> Option<FileResult> {
    let path = path.or_else(|| {
        let name = format!("{name}.{PROJECT_EXTENSION}");
        platform::choose_save_path(&name, tr("VibeImage project"), &[PROJECT_EXTENSION])
    })?;
    let saved = document::write_project(&document)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            let is_intact = |written: &[u8]| {
                document::read_project(written).is_ok_and(|read| read.has_same_content(&document))
            };
            codec::save_file(&path, &bytes, is_intact).map_err(|error| error.to_string())
        });
    Some(match saved {
        Ok(()) => FileResult::ProjectSaved {
            session,
            path,
            document: Box::new(document),
            close,
        },
        Err(reason) => FileResult::Notice(tf!("Can't save the project: {reason}", reason = reason)),
    })
}

pub fn export(
    name: &str,
    document: &Document,
    metadata: &Metadata,
    settings: ExportSettings,
) -> Option<FileResult> {
    let extensions = settings.format.extensions();
    // Suggests a new name, so that the original isn't replaced by accident.
    let name = format!("{name} {}.{}", tr("edited"), extensions.first()?);
    let path = platform::choose_save_path(&name, settings.format.name(), extensions)?;
    let options = EncodeOptions {
        quality: settings.quality,
        ..EncodeOptions::new(settings.format)
    };
    let saved = Composer::new()
        .render(document, settings.scale / 100.0)
        .map_err(|error| error.to_string())
        .and_then(|image| {
            let bytes =
                codec::encode(&image, metadata, options).map_err(|error| error.to_string())?;
            let is_intact = |written: &[u8]| {
                codec::decode_as(written, settings.format)
                    .is_ok_and(|read| read.pixels.size() == image.size())
            };
            codec::save_file(&path, &bytes, is_intact).map_err(|error| error.to_string())
        });
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Some(match saved {
        Err(reason) => FileResult::Notice(tf!(
            "Can't export {name}: {reason}",
            name = name,
            reason = reason
        )),
        Ok(()) => FileResult::Exported(path),
    })
}

pub fn copy_document(document: &Document) -> FileResult {
    copy_notice(
        Composer::new()
            .render(document, 1.0)
            .map_err(|error| error.to_string())
            .and_then(copy_pixels),
    )
}

pub fn merge(document: Box<Document>, ids: Vec<LayerId>) -> FileResult {
    match Composer::new().render(&document, 1.0) {
        Ok(image) => FileResult::Merged {
            before: document,
            ids,
            image: Arc::new(image),
        },
        Err(error) => FileResult::Notice(tf!("Can't merge the layers: {error}", error = error)),
    }
}

pub fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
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
        let clipboard = slot.as_mut().ok_or(tr("the clipboard is unavailable"))?;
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
