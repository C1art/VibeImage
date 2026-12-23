use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

use egui::{ColorImage, TextureHandle, TextureOptions};
use winit::event_loop::EventLoopProxy;

use crate::loader::AppEvent;

/// Enough for screens with a high scale factor.
const PIXELS: u32 = 192;
const MAX_KEPT: usize = 400;
const MAX_THREADS: usize = 4;

/// `None` if the image couldn't be read.
#[derive(Debug)]
pub struct Thumbnail {
    pub path: PathBuf,
    pub image: Option<ColorImage>,
}

enum Entry {
    Waiting(ColorImage),
    Ready(TextureHandle),
    Failed,
}

/// Small versions of the images that are visible in the gallery or the filmstrip.
pub struct Thumbnails {
    entries: HashMap<PathBuf, (Entry, u64)>,
    /// What this frame needs that isn't there yet.
    missing: Vec<PathBuf>,
    frame: u64,
    queue: Arc<Queue>,
    proxy: EventLoopProxy<AppEvent>,
    started: bool,
}

#[derive(Default)]
struct Queue {
    state: Mutex<QueueState>,
    changed: Condvar,
}

#[derive(Default)]
struct QueueState {
    wanted: Vec<PathBuf>,
    running: HashSet<PathBuf>,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> PathBuf {
        let mut state = self.lock();
        loop {
            if !state.wanted.is_empty() {
                let path = state.wanted.remove(0);
                state.running.insert(path.clone());
                return path;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Thumbnails {
    pub fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        Self {
            entries: HashMap::new(),
            missing: Vec::new(),
            frame: 0,
            queue: Arc::default(),
            proxy,
            started: false,
        }
    }

    /// The thumbnail of a file, or `None` while it loads. `Err` if there is none.
    pub fn get(
        &mut self,
        context: &egui::Context,
        path: &Path,
    ) -> Result<Option<(egui::TextureId, egui::Vec2)>, ()> {
        let Some((entry, last_used)) = self.entries.get_mut(path) else {
            self.missing.push(path.to_owned());
            return Ok(None);
        };
        *last_used = self.frame;
        if let Entry::Waiting(image) = entry {
            let image = std::mem::take(image);
            let texture = context.load_texture("thumbnail", image, TextureOptions::LINEAR);
            *entry = Entry::Ready(texture);
        }
        match entry {
            Entry::Ready(texture) => Ok(Some((texture.id(), texture.resolution_vec2()))),
            Entry::Waiting(_) => Ok(None),
            Entry::Failed => Err(()),
        }
    }

    /// Asks for what the last frame was missing, and drops what wasn't seen for longest.
    pub fn finish_frame(&mut self) {
        self.frame += 1;
        let missing = std::mem::take(&mut self.missing);
        if !missing.is_empty() && !self.started {
            self.started = true;
            if let Err(error) = self.start_workers() {
                eprintln!("VibeImage: can't load thumbnails: {error}");
            }
        }
        {
            // Things that scrolled out of view before their turn are forgotten.
            let mut state = self.queue.lock();
            state.wanted = missing
                .into_iter()
                .filter(|path| !state.running.contains(path))
                .collect();
        }
        self.queue.changed.notify_all();

        if self.entries.len() > MAX_KEPT {
            let mut ages: Vec<u64> = self.entries.values().map(|(_, used)| *used).collect();
            ages.sort_unstable_by(|a, b| b.cmp(a));
            // Never drops what is on screen right now.
            let oldest = ages[MAX_KEPT].min(self.frame.saturating_sub(2));
            self.entries.retain(|_, (_, used)| *used > oldest);
        }
    }

    pub fn on_loaded(&mut self, thumbnail: Thumbnail) {
        self.queue.lock().running.remove(&thumbnail.path);
        let entry = thumbnail.image.map_or(Entry::Failed, Entry::Waiting);
        self.entries.insert(thumbnail.path, (entry, self.frame));
    }

    /// Loads a thumbnail again after its file has changed.
    pub fn forget(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    fn start_workers(&self) -> io::Result<()> {
        let threads = thread::available_parallelism()
            .map_or(1, |count| count.get() / 2)
            .clamp(1, MAX_THREADS);
        for _ in 0..threads {
            let (queue, proxy) = (Arc::clone(&self.queue), self.proxy.clone());
            thread::Builder::new()
                .name("thumbnails".into())
                .spawn(move || {
                    loop {
                        let path = queue.next();
                        let image = codec::thumbnail(&path, PIXELS).ok().map(|image| {
                            let size = [image.size().width as usize, image.size().height as usize];
                            ColorImage::from_rgba_unmultiplied(size, image.as_bytes())
                        });
                        let event = AppEvent::Thumbnail(Thumbnail { path, image });
                        if proxy.send_event(event).is_err() {
                            return;
                        }
                    }
                })?;
        }
        Ok(())
    }
}
