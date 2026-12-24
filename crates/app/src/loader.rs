use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, Weak},
    thread::{self, JoinHandle},
    time::SystemTime,
};

use codec::{CodecError, Format, Metadata};
use crossbeam_channel::Sender;
use pixels::PixelBuffer;
use render::GpuImage;
use winit::event_loop::EventLoopProxy;

use crate::{
    convert::Progress,
    editor::WorkerEvent,
    files::FileResult,
    folder::Folder,
    gpu::{Gpu, GpuError},
    player::Player,
    thumbnails::Thumbnail,
};

/// Results from worker threads, delivered to the UI thread.
#[derive(Debug)]
pub enum AppEvent {
    GpuReady(Result<Gpu, GpuError>),
    ImageLoaded {
        path: PathBuf,
        result: Result<LoadedImage, CodecError>,
    },
    FolderListed {
        path: PathBuf,
        folder: Folder,
        /// When the file at `path` was changed last.
        modified: Option<SystemTime>,
    },
    /// The path was a folder instead of an image.
    FolderOpened {
        path: PathBuf,
        folder: Folder,
    },
    Thumbnail(Thumbnail),
    Converted(Progress),
    FileTask(FileResult),
    /// A file that was opened elsewhere, but belongs into this window.
    HandedOver(Option<PathBuf>),
    /// Results for an editor that has been closed since are recognized by its session.
    Editor {
        session: u64,
        event: WorkerEvent,
    },
}

/// A job for the file worker, or `None` when there is nothing to report.
type FileJob = Box<dyn FnOnce() -> Option<FileResult> + Send>;

#[derive(Debug)]
pub struct LoadedImage {
    pub gpu: GpuImage,
    pub format: Format,
    pub metadata: Metadata,
    pub file_size: u64,
    /// `None` if it isn't known, or there is no file.
    pub modified: Option<SystemTime>,
    /// Present for animated images only.
    pub player: Option<Player>,
    /// Kept only for images that have no file to read them from again.
    pub pixels: Option<Arc<PixelBuffer>>,
}

/// Runs slow work on background threads.
#[derive(Debug)]
pub struct Loader {
    current: Sender<PathBuf>,
    preload: Sender<(PathBuf, Weak<()>)>,
    folder: Sender<PathBuf>,
    files: Sender<FileJob>,
    file_thread: JoinHandle<()>,
    gpu: Arc<OnceLock<Gpu>>,
}

impl Loader {
    pub fn start(proxy: &EventLoopProxy<AppEvent>) -> io::Result<Self> {
        let gpu = Arc::new(OnceLock::new());
        let gpu_thread = {
            let (gpu, proxy) = (Arc::clone(&gpu), proxy.clone());
            move || {
                let result = Gpu::start();
                if let Ok(started) = &result {
                    let _ = gpu.set(started.clone());
                }
                // Sending fails only while the app is closing, here and below.
                let _ = proxy.send_event(AppEvent::GpuReady(result));
            }
        };
        thread::Builder::new()
            .name("gpu-start".into())
            .spawn(gpu_thread)?;

        let load = |gpu: Arc<OnceLock<Gpu>>, proxy: EventLoopProxy<AppEvent>| {
            move |path: PathBuf| {
                let result = load_image(&path, &gpu);
                // Checked only on failure, so that it never delays an image.
                let event = if result.is_err() && path.is_dir() {
                    let folder = Folder::inside(&path);
                    AppEvent::FolderOpened { path, folder }
                } else {
                    AppEvent::ImageLoaded { path, result }
                };
                let _ = proxy.send_event(event);
            }
        };
        let (files, file_thread) = file_worker(proxy.clone())?;
        Ok(Self {
            current: worker("load", load(Arc::clone(&gpu), proxy.clone()))?,
            // Separate, so that a slow neighbor never delays the image the user asked for.
            preload: preload_worker(load(Arc::clone(&gpu), proxy.clone()))?,
            files,
            file_thread,
            gpu,
            folder: worker("folder", {
                let proxy = proxy.clone();
                move |path: PathBuf| {
                    let folder = Folder::around(&path);
                    let modified = modified(&path);
                    let _ = proxy.send_event(AppEvent::FolderListed {
                        path,
                        folder,
                        modified,
                    });
                }
            })?,
        })
    }

    pub fn load(&self, path: &Path) {
        let _ = self.current.send(path.to_owned());
    }

    /// Skipped if the last strong reference to `token` is gone before its turn comes.
    pub fn preload(&self, path: &Path, token: Weak<()>) {
        let _ = self.preload.send((path.to_owned(), token));
    }

    /// Runs file operations one after another, in the order they were asked for.
    pub fn run_file_job(&self, job: impl FnOnce() -> Option<FileResult> + Send + 'static) {
        let _ = self.files.send(Box::new(job));
    }

    /// Waits for file operations that were already asked for, so that none is cut off.
    pub fn finish(self) {
        drop(self.files);
        // A panic there has already been reported.
        let _ = self.file_thread.join();
    }

    /// Shares the graphics device with jobs that produce images.
    pub fn gpu(&self) -> Arc<OnceLock<Gpu>> {
        Arc::clone(&self.gpu)
    }

    pub fn list_folder(&self, path: &Path) {
        let _ = self.folder.send(path.to_owned());
    }
}

/// Starts a thread that handles the newest request and skips the ones it replaced.
fn worker(
    name: &str,
    mut handle: impl FnMut(PathBuf) + Send + 'static,
) -> io::Result<Sender<PathBuf>> {
    let (sender, receiver) = crossbeam_channel::unbounded::<PathBuf>();
    thread::Builder::new().name(name.into()).spawn(move || {
        while let Ok(path) = receiver.recv() {
            handle(receiver.try_iter().last().unwrap_or(path));
        }
    })?;
    Ok(sender)
}

fn preload_worker(
    load: impl Fn(PathBuf) + Send + 'static,
) -> io::Result<Sender<(PathBuf, Weak<()>)>> {
    let (sender, receiver) = crossbeam_channel::unbounded::<(PathBuf, Weak<()>)>();
    thread::Builder::new()
        .name("preload".into())
        .spawn(move || {
            for (path, token) in receiver {
                // Holding on to it tells that loading has started.
                if let Some(_token) = token.upgrade() {
                    load(path);
                }
            }
        })?;
    Ok(sender)
}

fn file_worker(proxy: EventLoopProxy<AppEvent>) -> io::Result<(Sender<FileJob>, JoinHandle<()>)> {
    let (sender, receiver) = crossbeam_channel::unbounded::<FileJob>();
    let thread = thread::Builder::new().name("files".into()).spawn(move || {
        for job in receiver {
            if let Some(result) = job() {
                let _ = proxy.send_event(AppEvent::FileTask(result));
            }
        }
    })?;
    Ok((sender, thread))
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|file| file.modified()).ok()
}

fn load_image(path: &Path, gpu: &OnceLock<Gpu>) -> Result<LoadedImage, CodecError> {
    // Before reading, so that a change in the meantime is noticed later.
    let modified = modified(path);
    let bytes = codec::read_file(path)?;
    let format = Format::identify(&bytes, path).ok_or(CodecError::UnknownFormat)?;
    let decoded = codec::decode_as(&bytes, format)?;
    let file_size = bytes.len() as u64;
    let renderer = &gpu.wait().renderer;
    let image = renderer.upload(&decoded.pixels);
    drop(decoded.pixels);
    Ok(LoadedImage {
        gpu: image,
        format: decoded.format,
        metadata: decoded.metadata,
        file_size,
        modified,
        pixels: None,
        player: codec::is_animated(&bytes)
            .then(|| Player::start(bytes, Arc::clone(renderer)))
            .transpose()?,
    })
}
