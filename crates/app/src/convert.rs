//! Converts and resizes many images at once. The originals are never touched.

use crate::language::tr;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

use codec::{EncodeOptions, Format};

const FOLDER: &str = "Converted";
/// Every image in progress needs a lot of memory.
const MAX_THREADS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConvertSettings {
    /// `None` keeps the format where possible.
    pub format: Option<Format>,
    pub quality: u8,
    pub max_side: Option<u32>,
}

impl Default for ConvertSettings {
    fn default() -> Self {
        Self {
            format: Some(Format::Jpeg),
            quality: 90,
            max_side: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// Messages about the images that couldn't be converted.
    pub failed: Vec<String>,
    pub folder: PathBuf,
}

/// Runs in the background until everything is done or `cancelled` is set.
pub fn start(
    files: Vec<PathBuf>,
    settings: ConvertSettings,
    cancelled: Arc<AtomicBool>,
    report: impl Fn(Progress) + Send + Sync + 'static,
) -> io::Result<JoinHandle<()>> {
    let folder = files
        .first()
        .and_then(|file| file.parent())
        .unwrap_or(Path::new("."))
        .join(FOLDER);
    let threads = thread::available_parallelism()
        .map_or(1, |count| count.get().div_ceil(2))
        .clamp(1, MAX_THREADS);
    let progress = Mutex::new(Progress {
        done: 0,
        total: files.len(),
        failed: Vec::new(),
        folder: folder.clone(),
    });
    thread::Builder::new()
        .name("convert".into())
        .spawn(move || {
            let created = fs::create_dir_all(&folder);
            let next = AtomicUsize::new(0);
            let names = Mutex::new(HashSet::new());
            let work = || {
                while !cancelled.load(Ordering::Relaxed)
                    && let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let result = match &created {
                        Ok(()) => convert(file, &folder, settings, &names),
                        Err(error) => Err(error.to_string()),
                    };
                    let mut progress = progress.lock().unwrap_or_else(PoisonError::into_inner);
                    progress.done += 1;
                    if let Err(reason) = result {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        progress.failed.push(format!("{name}: {reason}"));
                    }
                    report(progress.clone());
                }
            };
            thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(work);
                }
            });
        })
}

fn convert(
    file: &Path,
    folder: &Path,
    settings: ConvertSettings,
    names: &Mutex<HashSet<PathBuf>>,
) -> Result<(), String> {
    let bytes = codec::read_file(file).map_err(|error| error.to_string())?;
    if codec::is_animated(&bytes) {
        return Err(tr("animations can't be converted").into());
    }
    let format = Format::identify(&bytes, file).ok_or(tr("this file type isn't supported"))?;
    let decoded = codec::decode_as(&bytes, format).map_err(|error| error.to_string())?;
    drop(bytes);
    let image = match settings.max_side {
        Some(side) => codec::shrink(decoded.pixels, side).map_err(|error| error.to_string())?,
        None => decoded.pixels,
    };
    let format = settings.format.unwrap_or_else(|| writable(format));
    let options = EncodeOptions {
        quality: settings.quality,
        ..EncodeOptions::new(format)
    };
    let encoded =
        codec::encode(&image, &decoded.metadata, options).map_err(|error| error.to_string())?;
    let target = unused_name(folder, &crate::files::stem(file), format, names);
    let is_intact = |written: &[u8]| {
        codec::decode_as(written, format).is_ok_and(|read| read.pixels.size() == image.size())
    };
    codec::save_file(&target, &encoded, is_intact).map_err(|error| error.to_string())
}

/// The same format if we can write it, or else the one that loses the least.
const fn writable(format: Format) -> Format {
    match format {
        Format::Heic | Format::Avif | Format::Raw => Format::Jpeg,
        Format::Svg | Format::Psd | Format::Ico => Format::Png,
        other => other,
    }
}

fn unused_name(
    folder: &Path,
    stem: &str,
    format: Format,
    names: &Mutex<HashSet<PathBuf>>,
) -> PathBuf {
    let extension = format.extensions().first().copied().unwrap_or_default();
    // Other threads may be about to write a file with the same name.
    let mut names = names.lock().unwrap_or_else(PoisonError::into_inner);
    let mut candidate = folder.join(format!("{stem}.{extension}"));
    let mut number = 2;
    while names.contains(&candidate) || candidate.exists() {
        candidate = folder.join(format!("{stem} ({number}).{extension}"));
        number += 1;
    }
    names.insert(candidate.clone());
    candidate
}

#[cfg(test)]
mod tests {
    use codec::Metadata;
    use pixels::{PixelBuffer, Rgba8, Size};

    use super::*;

    #[test]
    fn converting_never_replaces_files_and_reports_failures() {
        let folder = std::env::temp_dir().join(format!("vibeimage-convert-{}", std::process::id()));
        fs::create_dir_all(folder.join(FOLDER)).unwrap();
        let image = PixelBuffer::filled(Size::new(64, 32), Rgba8([9, 99, 199, 255])).unwrap();
        let mut files = Vec::new();
        for format in [Format::Png, Format::Bmp] {
            let bytes =
                codec::encode(&image, &Metadata::default(), EncodeOptions::new(format)).unwrap();
            files.push(folder.join(format!("a.{}", format.extensions()[0])));
            fs::write(files.last().unwrap(), bytes).unwrap();
        }
        files.push(folder.join("broken.png"));
        fs::write(&files[2], "nothing").unwrap();
        fs::write(folder.join(FOLDER).join("a.webp"), "older").unwrap();

        let settings = ConvertSettings {
            format: Some(Format::WebP),
            max_side: Some(16),
            ..ConvertSettings::default()
        };
        let (sender, receiver) = crossbeam_channel::unbounded();
        start(files, settings, Arc::default(), move |progress| {
            sender.send(progress).unwrap();
        })
        .unwrap();
        let last = receiver.iter().last().unwrap();

        assert_eq!((last.done, last.failed.len()), (3, 1));
        let output = folder.join(FOLDER);
        assert_eq!(fs::read(output.join("a.webp")).unwrap(), b"older");
        for name in ["a (2).webp", "a (3).webp"] {
            let written = codec::decode_file(&output.join(name)).unwrap();
            assert_eq!(written.pixels.size(), Size::new(16, 8));
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
