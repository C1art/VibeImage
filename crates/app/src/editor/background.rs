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
use cutout::{Model, PlainOptions, SILUETA, find_on_plain};
use document::{Effects, Filters, Layer, LayerContent, Mask};
use egui::Ui;
use pixels::Coverage;
use style::dialog_title;
use update::UpdateError;

use super::{Editor, WorkerEvent, dialog::EditorDialog, widgets::SliderRow};
use crate::language::tr;
use crate::tf;
use crate::ui::parts::{Answer, answer_buttons, hint, single_button};

const MODEL: Model = SILUETA;
const MEGABYTE: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalMethod {
    Plain,
    Ai,
}

#[derive(Clone, Copy, Debug)]
pub struct RemovalSettings {
    pub method: RemovalMethod,
    pub plain: PlainOptions,
}

impl Default for RemovalSettings {
    fn default() -> Self {
        Self {
            method: RemovalMethod::Plain,
            plain: PlainOptions {
                tolerance: DEFAULT_TOLERANCE,
                inside: false,
            },
        }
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
    Working,
}

#[derive(Debug)]
pub enum RemovalEvent {
    ModelIsMissing,
    Downloaded(u64),
    Working,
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

impl Editor {
    pub(super) fn open_background_removal(&mut self) {
        self.dialog = Some(EditorDialog::RemoveBackground(RemovalStep::Choose(None)));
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
            settings: self.settings.removal,
            may_download,
            cancelled: Arc::clone(&cancelled),
            report,
        };
        self.removal = Some(Removal { layer, cancelled });
        self.dialog = Some(EditorDialog::RemoveBackground(RemovalStep::Working));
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
            RemovalEvent::Working => {
                self.removal = Some(removal);
                RemovalStep::Working
            }
            RemovalEvent::Failed(reason) => RemovalStep::Choose(Some(tf!(
                "Can't remove the background: {reason}",
                reason = reason
            ))),
            RemovalEvent::Found(None) => {
                RemovalStep::Choose(Some(match self.settings.removal.method {
                    RemovalMethod::Plain => tr(
                        "There is no plain background at the edges. Try AI, or another tolerance.",
                    )
                    .into(),
                    RemovalMethod::Ai => tr("The AI found nothing that stands out.").into(),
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
                ..Mask::default()
            });
        });
        self.select_layer(Some(id));
        self.paints_mask = true;
        Some(tr("Background hidden. The brush brings parts back, the eraser hides more.").into())
    }

    pub(super) fn show_background_removal(
        &mut self,
        ui: &mut Ui,
        step: &RemovalStep,
        answer: &mut Option<Answer>,
    ) {
        dialog_title(ui, tr("Remove background"));
        let megabytes = MODEL.bytes / MEGABYTE;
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
            RemovalStep::Downloading(bytes) => {
                ui.label(tr("Downloading the AI model…"));
                let text = tf!(
                    "{done} of {size} MB",
                    done = bytes / MEGABYTE,
                    size = megabytes
                );
                let share = *bytes as f32 / MODEL.bytes as f32;
                ui.add(egui::ProgressBar::new(share).desired_height(8.0));
                hint(ui, text);
                single_button(ui, tr("Cancel"), answer);
            }
            RemovalStep::Working => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Looking for the background…"));
                });
                single_button(ui, tr("Cancel"), answer);
            }
        }
    }

    fn show_methods(&mut self, ui: &mut Ui, megabytes: u64) {
        const METHODS: [RemovalMethod; 2] = [RemovalMethod::Plain, RemovalMethod::Ai];
        let settings = &mut self.settings.removal;
        let picked = METHODS.iter().position(|method| *method == settings.method);
        if let Some(index) = style::chips(ui, &[tr("Simple"), tr("AI")], picked) {
            settings.method = METHODS[index];
        }
        match settings.method {
            RemovalMethod::Plain => hint(
                ui,
                tr("For plain backgrounds, as in logos and product photos."),
            ),
            RemovalMethod::Ai => hint(
                ui,
                tf!(
                    "For photos. Takes a few seconds, and downloads {size} MB the first time.",
                    size = megabytes
                ),
            ),
        }
        if settings.method == RemovalMethod::Plain {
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
        hint(
            ui,
            tr("Nothing is deleted: a mask hides the background, and you can still change it."),
        );
    }
}

struct Job {
    layer: Layer,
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
        let model = match self.settings.method {
            RemovalMethod::Plain => None,
            RemovalMethod::Ai => match self.model()? {
                Some(model) => Some(model),
                None => return Ok(RemovalEvent::ModelIsMissing),
            },
        };
        self.report(RemovalEvent::Working);

        // The colors as they are shown, but without anything that blurs or adds edges.
        let mut layer = self.layer.clone();
        layer.mask = None;
        layer.filters = Filters::default();
        layer.effects = Effects::default();
        let image = Composer::new()
            .thumbnail(&layer, u32::MAX)
            .map_err(|error| error.to_string())?;
        if self.is_cancelled() {
            return Ok(RemovalEvent::Found(None));
        }
        let found = match model {
            None => find_on_plain(&image, self.settings.plain),
            Some(model) => MODEL
                .find_subject(model, &image)
                .map_err(|error| error.to_string())?,
        };
        Ok(RemovalEvent::Found(found))
    }

    /// `None` if it has to be downloaded first and nobody has agreed to that yet.
    fn model(&self) -> Result<Option<Vec<u8>>, String> {
        let folder = library::models_folder().map_err(|error| error.to_string())?;
        let path = folder.join(MODEL.file_name);
        match fs::read(&path) {
            Ok(file) if update::has_checksum(&file, MODEL.sha256) => return Ok(Some(file)),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.to_string()),
            _ if !self.may_download => return Ok(None),
            _ => {}
        }
        let mut reported = 0;
        self.report(RemovalEvent::Downloaded(0));
        let download = update::Download {
            url: MODEL.url,
            sha256: MODEL.sha256,
            max_bytes: MODEL.bytes,
        };
        let result = download.save(&path, |bytes| {
            if bytes - reported >= MODEL.bytes / 200 {
                reported = bytes;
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
