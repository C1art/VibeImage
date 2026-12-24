//! Removing the background of a layer, which hides it with a mask.

use std::{
    fs, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use compose::Composer;
use cutout::{BIREFNET, CutoutError, Model, PlainOptions, Progress, SILUETA, find_on_plain};
use document::{Effects, Filters, Layer, LayerContent, Mask, MaskEdges, Region, Retouch};
use egui::Ui;
use library::BackgroundRemoval;
use pixels::{Coverage, PixelBuffer, Size};
use style::dialog_title;
use update::UpdateError;

use super::{Editor, WantedSettings, WorkerEvent, dialog::EditorDialog, widgets::SliderRow};
use crate::language::tr;
use crate::platform;
use crate::tf;
use crate::ui::parts::{Answer, answer_buttons, hint, single_button};

const MEGABYTE: u64 = 1_000_000;

#[derive(Clone, Copy, Debug)]
pub struct RemovalSettings {
    pub method: BackgroundRemoval,
    pub plain: PlainOptions,
}

impl RemovalSettings {
    pub const fn new(method: BackgroundRemoval) -> Self {
        Self {
            method,
            plain: PlainOptions {
                tolerance: DEFAULT_TOLERANCE,
                inside: false,
            },
        }
    }
}

/// `None` if the method doesn't need one.
const fn model_for(method: BackgroundRemoval) -> Option<Model> {
    match method {
        BackgroundRemoval::Best => Some(BIREFNET),
        BackgroundRemoval::Fast => Some(SILUETA),
        BackgroundRemoval::Plain => None,
    }
}

const DEFAULT_TOLERANCE: f32 = 0.1;

#[derive(Clone, Debug)]
pub enum RemovalStep {
    /// With what went wrong the last time.
    Choose(Option<String>),
    AskToDownload,
    /// How many bytes have arrived.
    Downloading(u64),
    /// The share of the work that is done.
    Working(f32),
}

#[derive(Debug)]
pub enum RemovalEvent {
    ModelIsMissing,
    Downloaded(u64),
    Working(f32),
    /// `None` if nothing could be told apart.
    Found(Option<Coverage>),
    Failed(String),
}

/// A removal in progress. Dropping it cancels it.
pub struct Removal {
    layer: Layer,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Removal {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub const fn has_background(layer: &Layer) -> bool {
    matches!(layer.content, LayerContent::Image(_))
}

pub(super) const fn removal_dialog() -> EditorDialog {
    EditorDialog::RemoveBackground(RemovalStep::Choose(None))
}

impl Editor {
    pub(super) fn open_background_removal(&mut self) {
        self.dialog = Some(removal_dialog());
    }

    pub(super) fn cancel_background_removal(&mut self) {
        self.removal = None;
    }

    pub(super) fn start_background_removal(&mut self, may_download: bool) {
        let Some(layer) = self.selected_layer().cloned() else {
            return;
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let report = Arc::clone(&self.report);
        let job = Job {
            layer: layer.clone(),
            region: self.selected_region(),
            settings: self.settings.removal,
            may_download,
            cancelled: Arc::clone(&cancelled),
            report,
        };
        self.removal = Some(Removal { layer, cancelled });
        self.dialog = Some(EditorDialog::RemoveBackground(RemovalStep::Working(0.0)));
        let thread = thread::Builder::new().name("remove-background".into());
        if let Err(error) = thread.spawn(move || job.run()) {
            self.on_removal_event(RemovalEvent::Failed(error.to_string()));
        }
    }

    pub(super) fn on_removal_event(&mut self, event: RemovalEvent) -> Option<String> {
        let removal = self.removal.take()?;
        let step = match event {
            RemovalEvent::ModelIsMissing => RemovalStep::AskToDownload,
            RemovalEvent::Downloaded(bytes) => {
                self.removal = Some(removal);
                RemovalStep::Downloading(bytes)
            }
            RemovalEvent::Working(share) => {
                self.removal = Some(removal);
                RemovalStep::Working(share)
            }
            RemovalEvent::Failed(reason) => RemovalStep::Choose(Some(tf!(
                "Can't remove the background: {reason}",
                reason = reason
            ))),
            RemovalEvent::Found(None) => {
                RemovalStep::Choose(Some(match self.settings.removal.method {
                    BackgroundRemoval::Plain => tr(
                        "There is no plain background at the edges. Try AI, or another tolerance.",
                    )
                    .into(),
                    _ => tr("The AI found nothing that stands out. It can help to select the area around the subject first.").into(),
                }))
            }
            RemovalEvent::Found(Some(found)) => {
                self.dialog = None;
                return self.hide_background(&removal.layer, found);
            }
        };
        self.dialog = Some(EditorDialog::RemoveBackground(step));
        None
    }

    fn hide_background(&mut self, before: &Layer, found: Coverage) -> Option<String> {
        let id = before.id();
        let layer = self.document().layer(id)?;
        if layer.content != before.content || layer.retouches != before.retouches {
            return None;
        }
        self.edit_layer(id, |layer| {
            layer.mask = Some(Mask {
                enabled: true,
                shape: Some(Arc::new(found)),
                edges: MaskEdges {
                    cleans_colors: true,
                    ..MaskEdges::default()
                },
                ..Mask::default()
            });
        });
        // Its outline would lie over the result.
        self.selection = None;
        self.select_layer(Some(id));
        self.paints_mask = true;
        self.wanted_settings = Some(WantedSettings::Mask);
        Some(tr("Background hidden. The brush brings parts back, the eraser hides more.").into())
    }

    pub(super) fn show_background_removal(
        &mut self,
        ui: &mut Ui,
        step: &RemovalStep,
        answer: &mut Option<Answer>,
    ) {
        dialog_title(ui, tr("Remove background"));
        let model = model_for(self.settings.removal.method);
        let bytes = model.map_or(0, |model| model.bytes);
        let megabytes = bytes / MEGABYTE;
        match step {
            RemovalStep::Choose(problem) => {
                self.show_methods(ui, megabytes);
                if let Some(problem) = problem {
                    ui.colored_label(ui.visuals().warn_fg_color, problem);
                }
                answer_buttons(ui, tr("Remove"), None, answer);
            }
            RemovalStep::AskToDownload => {
                ui.label(tf!(
                    "The AI model has to be downloaded once ({size} MB, from GitHub).",
                    size = megabytes
                ));
                ui.label(tr(
                    "It runs on this PC. Your images are never sent anywhere.",
                ));
                answer_buttons(ui, tr("Download"), None, answer);
            }
            RemovalStep::Downloading(done) => {
                ui.label(tr("Downloading the AI model…"));
                let text = tf!(
                    "{done} of {size} MB",
                    done = done / MEGABYTE,
                    size = megabytes
                );
                let share = *done as f32 / bytes.max(1) as f32;
                ui.add(egui::ProgressBar::new(share).desired_height(8.0));
                hint(ui, text);
                single_button(ui, tr("Cancel"), answer);
            }
            RemovalStep::Working(share) => {
                ui.label(tr("Looking for the background…"));
                let share = ui.ctx().animate_value_with_time(
                    ui.scope_id().with("share"),
                    *share,
                    // The network takes longer than this for each of its parts.
                    0.6,
                );
                ui.add(egui::ProgressBar::new(share).desired_height(8.0));
                single_button(ui, tr("Cancel"), answer);
            }
        }
    }

    fn show_methods(&mut self, ui: &mut Ui, megabytes: u64) {
        const METHODS: [BackgroundRemoval; 3] = [
            BackgroundRemoval::Best,
            BackgroundRemoval::Fast,
            BackgroundRemoval::Plain,
        ];
        let settings = &mut self.settings.removal;
        let picked = METHODS.iter().position(|method| *method == settings.method);
        let names = [tr("AI, best quality"), tr("AI, fast"), tr("Plain color")];
        if let Some(index) = style::chips(ui, &names, picked) {
            settings.method = METHODS[index];
        }
        match settings.method {
            BackgroundRemoval::Best => {
                hint(
                    ui,
                    tr("For photos of all kinds, with hair and fine details. Takes some seconds."),
                );
            }
            BackgroundRemoval::Fast => hint(
                ui,
                tr("For clear photos of one subject, on PCs with little memory. Less accurate."),
            ),
            BackgroundRemoval::Plain => {
                hint(
                    ui,
                    tr("For plain backgrounds, as in logos and product photos."),
                );
                let explanation = tr("How different the colors may be");
                SliderRow::percent(tr("Tolerance"), explanation, 0.0, DEFAULT_TOLERANCE)
                    .show(ui, &mut settings.plain.tolerance);
                style::toggle(
                    ui,
                    &mut settings.plain.inside,
                    tr("Also inside the picture"),
                )
                .on_hover_text(tr("Also removes these colors from holes, as in letters"));
            }
        }
        if megabytes > 0 {
            hint(
                ui,
                tf!("Downloads {size} MB the first time.", size = megabytes),
            );
        }
        hint(
            ui,
            if self.selection.is_some() {
                tr("Only looks at the selected area. Everything else is hidden.")
            } else {
                tr("If there are several subjects, select an area around one of them first.")
            },
        );
    }
}

struct Job {
    layer: Layer,
    /// Where to look, in the pixels of the layer.
    region: Option<Region>,
    settings: RemovalSettings,
    may_download: bool,
    cancelled: Arc<AtomicBool>,
    report: Arc<dyn Fn(WorkerEvent) + Send + Sync>,
}

impl Job {
    fn run(self) {
        let event = self.find().unwrap_or_else(RemovalEvent::Failed);
        self.report(event);
    }

    fn report(&self, event: RemovalEvent) {
        let cancelled = Arc::clone(&self.cancelled);
        (self.report)(WorkerEvent::Removal { cancelled, event });
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn find(&self) -> Result<RemovalEvent, String> {
        let model = match model_for(self.settings.method) {
            None => None,
            Some(model) => {
                let Some(file) = self.file_of(&model)? else {
                    return Ok(RemovalEvent::ModelIsMissing);
                };
                if platform::free_memory().is_some_and(|free| free < model.memory) {
                    return Err(tr(
                        "there is not enough free memory. Close other apps or try another method",
                    )
                    .into());
                }
                Some((model, file))
            }
        };
        self.report(RemovalEvent::Working(0.0));

        let image = pixels_of(&self.layer)?;
        let search = match &self.region {
            Some(region) => match Search::new(&self.layer, &image, region)? {
                Some(search) => Some(search),
                None => return Ok(RemovalEvent::Found(None)),
            },
            None => None,
        };
        if self.is_cancelled() {
            return Ok(RemovalEvent::Found(None));
        }
        let part = search.as_ref().map_or(&image, |search| &search.image);
        let found = match model {
            None => find_on_plain(part, self.settings.plain),
            Some((model, file)) => {
                let mut progress = |share| {
                    self.report(RemovalEvent::Working(share));
                    !self.is_cancelled()
                };
                match model.find_subject(file, part, Progress(&mut progress)) {
                    Err(CutoutError::Cancelled) => None,
                    found => found.map_err(|error| error.to_string())?,
                }
            }
        };
        let found = match (found, search) {
            (Some(found), Some(search)) => search.placed(&found, image.size()),
            (found, _) => found,
        };
        Ok(RemovalEvent::Found(found))
    }

    /// `None` if it has to be downloaded first and nobody has agreed to that yet.
    fn file_of(&self, model: &Model) -> Result<Option<Vec<u8>>, String> {
        let folder = library::models_folder().map_err(|error| error.to_string())?;
        let path = folder.join(model.file_name);
        match fs::read(&path) {
            Ok(file) if update::has_checksum(&file, model.sha256) => return Ok(Some(file)),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.to_string()),
            _ if !self.may_download => return Ok(None),
            _ => {}
        }
        let mut reported = None;
        self.report(RemovalEvent::Downloaded(0));
        let download = update::Download {
            url: model.url,
            sha256: model.sha256,
            max_bytes: model.bytes,
        };
        let result = download.save(&path, |bytes| {
            let step = bytes / (model.bytes / 200);
            if reported != Some(step) {
                reported = Some(step);
                self.report(RemovalEvent::Downloaded(bytes));
            }
            !self.is_cancelled()
        });
        match result {
            Ok(()) => fs::read(&path).map(Some).map_err(|error| error.to_string()),
            Err(UpdateError::Cancelled) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// A layer with its colors as they are shown, but without anything that blurs or adds edges.
pub(super) fn appearance(layer: &Layer) -> Layer {
    let mut layer = layer.clone();
    layer.filters = Filters {
        blur: 0.0,
        sharpen: 0.0,
        ..layer.filters
    };
    layer.effects = Effects::default();
    layer
}

fn pixels_of(layer: &Layer) -> Result<PixelBuffer, String> {
    let mut layer = appearance(layer);
    layer.mask = None;
    Composer::new()
        .thumbnail(&layer, u32::MAX)
        .map_err(|error| error.to_string())
}

/// The selected part of an image.
struct Search {
    image: PixelBuffer,
    left: usize,
    top: usize,
    /// How much of every pixel is selected.
    selected: Vec<u8>,
}

impl Search {
    /// `None` if nothing of the image is selected.
    fn new(layer: &Layer, image: &PixelBuffer, region: &Region) -> Result<Option<Self>, String> {
        let mut selected = layer.clone();
        selected.retouches.push(Retouch::Keep(region.clone()));
        let selected = pixels_of(&selected)?;
        let (width, height) = (image.size().width as usize, image.size().height as usize);
        let (mut left, mut right, mut top, mut bottom) = (width, 0, height, 0);
        for (index, pixel) in selected.pixels().iter().enumerate() {
            if pixel[3] > 0 {
                let (x, y) = (index % width, index / width);
                (left, right) = (left.min(x), right.max(x + 1));
                (top, bottom) = (top.min(y), bottom.max(y + 1));
            }
        }
        if left >= right {
            return Ok(None);
        }
        let rows = || (top..bottom).map(|y| y * width + left..y * width + right);
        let part = rows().flat_map(|row| image.pixels()[row].as_flattened());
        let size = Size::new((right - left) as u32, (bottom - top) as u32);
        let part = PixelBuffer::from_rgba(size, part.copied().collect());
        let share = |index: usize| {
            let (part, whole) = (selected.pixels()[index][3], image.pixels()[index][3]);
            (u32::from(part) * 255 / u32::from(whole.max(1))).min(255) as u8
        };
        Ok(Some(Self {
            image: part.map_err(|error| error.to_string())?,
            left,
            top,
            selected: rows().flatten().map(share).collect(),
        }))
    }

    /// What was found in this part, for an image of `size`.
    fn placed(&self, found: &Coverage, size: Size) -> Option<Coverage> {
        let width = size.width as usize;
        let mut values = vec![0; width * size.height as usize];
        let columns = self.image.size().width as usize;
        let rows = values.chunks_exact_mut(width).skip(self.top);
        let found = found.values().chunks_exact(columns);
        for ((row, found), selected) in rows.zip(found).zip(self.selected.chunks_exact(columns)) {
            for ((value, found), selected) in row[self.left..].iter_mut().zip(found).zip(selected) {
                *value = (u16::from(*found) * u16::from(*selected) / 255) as u8;
            }
        }
        Coverage::new(size, values).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the network and Windows"]
    fn github_can_be_reached_for_models() {
        let folder = std::env::temp_dir().join(format!("vibeimage-model-{}", std::process::id()));
        let path = folder.join(SILUETA.file_name);
        let download = update::Download {
            url: SILUETA.url,
            sha256: SILUETA.sha256,
            max_bytes: SILUETA.bytes,
        };
        download.save(&path, |_| true).unwrap();
        let whole = fs::read(&path).unwrap();

        // As if the app had been closed in the middle of it.
        let half = whole.len() / 2;
        fs::remove_file(&path).unwrap();
        fs::write(path.with_extension("part"), &whole[..half]).unwrap();
        let mut first = None;
        download
            .save(&path, |bytes| {
                first.get_or_insert(bytes);
                true
            })
            .unwrap();
        assert!(first.is_some_and(|bytes| bytes > half as u64));
        assert!(fs::read(&path).unwrap() == whole);
        fs::remove_dir_all(&folder).unwrap();
    }
}
