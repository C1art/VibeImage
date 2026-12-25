//! The layer editor. Nothing here runs or loads until the user opens it.

mod background;
mod bars;
mod canvas;
mod color;
mod commands;
mod content;
mod dialog;
mod geometry;
mod keys;
mod layers;
mod mask;
mod overlay;
mod paint;
mod properties;
mod selection;
mod shortcuts;
mod tones;
mod tool;
mod widgets;
mod worker;

use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

use codec::Metadata;
use compose::PixelArea;
use document::{Document, EditKey, History, Layer, LayerId, Point};
use library::EditorSettings;
use pixels::{Rgba8, Size};
use render::Renderer;

use crate::tf;
use crate::{command::Command, view::View};
use background::Removal;
use canvas::Drag;
use dialog::EditorDialog;
use geometry::Area;
use selection::Selection;
use tones::{Channel, Histogram};
use tool::ToolSettings;
use worker::{PREVIEW_SCALES, Preview, PreviewRequest, PreviewWorker, area_to_compose};

pub use shortcuts::EDITOR_SHORTCUTS;
pub use tool::{ExportSettings, Tool};
pub use worker::WorkerEvent;

/// Things the editor needs the app to do, because they involve files or the clipboard.
#[derive(Clone, Debug)]
pub enum EditorAction {
    Close(Close),
    /// Something that isn't about the picture.
    Run(Command),
    SaveProject {
        choose_path: bool,
        /// What to do once it is saved.
        close: Option<Close>,
    },
    Export(ExportSettings),
    AddImages,
    /// An image to put behind this layer.
    PickBackground(LayerId),
    Paste,
    /// Copies the whole canvas of a document.
    Copy(Box<Document>),
    /// Replaces the layers with the composed picture of a document that has only them.
    Merge(Box<Document>, Vec<LayerId>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CloneSource {
    Place(Point),
    Offset(Point),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Close {
    /// Go back to viewing.
    Editor,
    App,
    /// Look at another file.
    Open(PathBuf),
}

/// What an editor starts from.
#[derive(Debug)]
pub struct EditorSource {
    pub name: String,
    pub document: Document,
    /// Set when this was opened from a project file.
    pub project_path: Option<PathBuf>,
    pub metadata: Metadata,
    /// Whether removing the background is the first thing to do.
    pub removes_background: bool,
}

/// What the user will want to change next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WantedSettings {
    /// Such as the color of a shape, which comes first.
    Content,
    Mask,
}

pub struct Editor {
    pub name: String,
    pub project_path: Option<PathBuf>,
    pub metadata: Metadata,
    history: History,
    saved: Document,
    /// Goes up with every change, so results can be matched to the document they belong to.
    revision: u64,
    /// Revision, scale, area and revealed layer of the last preview that was asked for.
    requested: Option<(u64, f32, PixelArea, Option<LayerId>)>,
    worker: PreviewWorker,
    /// For other threads that work for the editor.
    report: Arc<dyn Fn(WorkerEvent) + Send + Sync>,
    removal: Option<Removal>,
    preview: Option<Preview>,
    /// The whole canvas in less detail, behind the preview.
    overview: Option<Preview>,
    histogram: Option<Box<Histogram>>,
    thumbnails: HashMap<LayerId, egui::TextureHandle>,
    new_thumbnails: Vec<(LayerId, pixels::PixelBuffer)>,
    content_sizes: HashMap<LayerId, Size>,
    fonts: Vec<String>,
    view: View,
    /// Shows the last preview of the canvas before it changed its size, until there is a new one.
    previous_view: Option<View>,
    canvas_rect: egui::Rect,
    pixels_per_point: f32,
    selected: Option<LayerId>,
    selection: Option<Selection>,
    /// Where the clone tool copies from: a place on the canvas until the first stroke, which
    /// fixes the distance.
    clone_source: Option<CloneSource>,
    curve_channel: Channel,
    /// The curve point being dragged.
    curve_point: Option<usize>,
    tool: Tool,
    settings: ToolSettings,
    export: ExportSettings,
    paints_mask: bool,
    /// Whether the brush shows what the mask hides.
    reveals_hidden: bool,
    /// Set when some settings of the selected layer should come into view.
    wanted_settings: Option<WantedSettings>,
    drag: Option<Drag>,
    /// Revision when the drag began, for cancelling it.
    drag_revision: u64,
    /// End of the last stroke on the canvas, where a straight line can start.
    stroke_end: Option<Point>,
    crop: Option<Area>,
    straighten: f32,
    guides: (Option<f32>, Option<f32>),
    dialog: Option<EditorDialog>,
    /// Where the last copied area came from, so that pasting puts it back in place.
    copied_from: Option<Area>,
    renaming: Option<(LayerId, String)>,
    /// Set when new text should be ready to be typed.
    focus_text: bool,
    font_filter: String,
}

impl Editor {
    pub fn new(
        source: EditorSource,
        saved: &EditorSettings,
        renderer: Arc<Renderer>,
        report: impl Fn(WorkerEvent) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let report: Arc<dyn Fn(WorkerEvent) + Send + Sync> = Arc::new(report);
        let for_worker = Arc::clone(&report);
        Ok(Self {
            name: source.name,
            project_path: source.project_path,
            metadata: source.metadata,
            selected: source.document.layers().last().map(Layer::id),
            saved: source.document.clone(),
            history: History::new(source.document),
            revision: 0,
            requested: None,
            worker: PreviewWorker::start(renderer, move |event| for_worker(event))?,
            report,
            removal: None,
            preview: None,
            overview: None,
            histogram: None,
            thumbnails: HashMap::new(),
            new_thumbnails: Vec::new(),
            content_sizes: HashMap::new(),
            fonts: Vec::new(),
            // Replaced once the space for the canvas is known.
            view: View::new(Size::new(1, 1), [1.0, 1.0]),
            previous_view: None,
            canvas_rect: egui::Rect::NOTHING,
            pixels_per_point: 1.0,
            selection: None,
            clone_source: None,
            curve_channel: Channel::default(),
            curve_point: None,
            tool: Tool::Move,
            settings: ToolSettings::restore(saved),
            export: ExportSettings::restore(saved),
            paints_mask: false,
            reveals_hidden: true,
            wanted_settings: None,
            drag: None,
            drag_revision: 0,
            stroke_end: None,
            crop: None,
            straighten: 0.0,
            guides: (None, None),
            dialog: source.removes_background.then(background::removal_dialog),
            copied_from: None,
            renaming: None,
            focus_text: false,
            font_filter: String::new(),
        })
    }

    pub fn document(&self) -> &Document {
        self.history.document()
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.revision > 0 && *self.document() != self.saved
    }

    pub fn mark_saved(&mut self, document: Document) {
        self.saved = document;
    }

    /// Whether a question has to be answered first.
    pub const fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    /// Where the picture is in the window.
    pub const fn canvas_rect(&self) -> egui::Rect {
        self.canvas_rect
    }

    /// The tools as they are set now, for the next time.
    pub fn settings_to_save(&self) -> EditorSettings {
        tool::to_save(&self.settings, &self.export)
    }

    /// Asks what to do about unsaved changes, or closes right away if there are none.
    pub fn request_close(&mut self, close: Close) -> Option<EditorAction> {
        if self.has_unsaved_changes() {
            self.dialog = Some(EditorDialog::Unsaved(close));
            None
        } else {
            Some(EditorAction::Close(close))
        }
    }

    pub fn on_worker_event(&mut self, event: WorkerEvent) -> Option<String> {
        match event {
            WorkerEvent::Preview(preview, content_sizes) => {
                self.content_sizes = content_sizes;
                self.preview = Some(*preview);
                None
            }
            WorkerEvent::Overview(overview, histogram) => {
                self.overview = Some(*overview);
                self.histogram = Some(histogram);
                None
            }
            WorkerEvent::Thumbnails(thumbnails) => {
                self.new_thumbnails.extend(thumbnails);
                None
            }
            WorkerEvent::Selected(outlines, combine) => {
                let found = Selection::from_outlines(outlines);
                self.selection = Selection::combined(self.selection.take(), found, combine);
                None
            }
            WorkerEvent::TonalRange(id, range) => {
                self.finish_auto_levels(id, range);
                None
            }
            WorkerEvent::Backdrop(id, image) => {
                self.add_blurred_background(id, image);
                None
            }
            WorkerEvent::Removal { cancelled, event } => {
                if cancelled.load(Ordering::Relaxed) {
                    None
                } else {
                    self.on_removal_event(event)
                }
            }
            WorkerEvent::Fonts(fonts) => {
                self.fonts = fonts;
                None
            }
            WorkerEvent::Failed(reason) => {
                Some(tf!("Can't show the image: {reason}", reason = reason))
            }
        }
    }

    fn edit<T>(&mut self, change: impl FnOnce(&mut Document) -> T) -> T {
        self.revision += 1;
        // A stroke or drag in progress would otherwise go on in what is now something else.
        self.drag = None;
        self.history.edit(change)
    }

    /// For sliders and drags: one undo step until [`finish_edit`](Self::finish_edit).
    fn edit_continuously(
        &mut self,
        layer: LayerId,
        what: &'static str,
        change: impl FnOnce(&mut Layer),
    ) {
        self.edit_with_key(Some(layer), what, |document| {
            if let Some(layer) = document.layer_mut(layer) {
                change(layer);
            }
        });
    }

    fn edit_with_key<T>(
        &mut self,
        layer: Option<LayerId>,
        what: &'static str,
        change: impl FnOnce(&mut Document) -> T,
    ) -> T {
        self.revision += 1;
        self.history
            .edit_continuously(EditKey { layer, what }, change)
    }

    fn edit_layer(&mut self, id: LayerId, change: impl FnOnce(&mut Layer)) {
        self.edit(|document| {
            if let Some(layer) = document.layer_mut(id) {
                change(layer);
            }
        });
    }

    fn finish_edit(&mut self) {
        self.history.finish_edit();
    }

    fn undo(&mut self) {
        if self.history.undo() {
            self.after_history_change();
        }
    }

    fn redo(&mut self) {
        if self.history.redo() {
            self.after_history_change();
        }
    }

    fn after_history_change(&mut self) {
        self.revision += 1;
        self.drag = None;
        let is_gone = self
            .selected
            .is_some_and(|id| self.document().layer(id).is_none());
        if is_gone {
            let top = self.document().layers().last().map(Layer::id);
            self.select_layer(top);
        }
    }

    fn selected_layer(&self) -> Option<&Layer> {
        self.document().layer(self.selected?)
    }

    fn select_layer(&mut self, id: Option<LayerId>) {
        self.finish_edit();
        if self.selected != id {
            self.paints_mask = false;
        }
        self.selected = id;
    }

    fn set_tool(&mut self, tool: Tool) {
        self.finish_edit();
        self.drag = None;
        self.crop = (tool == Tool::Crop).then(|| Area::whole(self.document().canvas()));
        self.straighten = 0.0;
        self.tool = tool;
    }

    /// `None` for new text until it has been composed for the first time.
    fn content_size(&self, layer: &Layer) -> Option<Size> {
        layer
            .content
            .size()
            .or_else(|| self.content_sizes.get(&layer.id()).copied())
    }

    /// Asks for a new preview if the document or the view calls for one.
    fn update_preview(&mut self) {
        let needed = self.view.scale();
        let scale = PREVIEW_SCALES
            .into_iter()
            .find(|scale| *scale >= needed)
            .unwrap_or(1.0);
        let visible = self.visible_area(scale);
        let revealed = self.revealed_layer();
        let is_enough =
            self.requested
                .is_some_and(|(revision, requested_scale, area, was_revealed)| {
                    (revision, requested_scale, was_revealed) == (self.revision, scale, revealed)
                        && area.contains(visible)
                });
        if is_enough {
            return;
        }
        let mut document = self.document().clone();
        let area = area_to_compose(compose::scaled_canvas(&document, scale), visible);
        self.requested = Some((self.revision, scale, area, revealed));
        if let Some(layer) = revealed.and_then(|id| document.layer_mut(id)) {
            // They would go around the hidden parts as well.
            layer.effects = document::Effects::default();
        }
        if self.crop.is_some() && self.straighten != 0.0 {
            document.straighten(self.straighten.to_radians());
        }
        self.worker.preview(PreviewRequest {
            document,
            scale,
            area,
            revealed,
        });
    }

    /// The part of the canvas that can be seen, in pixels of a preview at `scale`.
    fn visible_area(&self, scale: f32) -> PixelArea {
        let rect = self.canvas_rect;
        let corners = [rect.min, rect.max].map(|corner| {
            let point = self.to_canvas(corner);
            Point::new(point.x * scale, point.y * scale)
        });
        let whole = PixelArea::whole(compose::scaled_canvas(self.document(), scale));
        let visible = PixelArea::around(corners).intersection(whole);
        if visible.is_empty() {
            // Previews need at least one pixel.
            PixelArea::whole(Size::new(1, 1))
        } else {
            visible
        }
    }

    fn set_straighten(&mut self, degrees: f32) {
        if self.straighten != degrees {
            self.straighten = degrees;
            if let Some(crop) = &mut self.crop {
                let aspect = crop.width() / crop.height();
                let canvas = self.history.document().canvas();
                *crop = Area::within_turned(canvas, degrees.to_radians(), aspect);
            }
            // The document itself only changes once the crop is applied.
            self.requested = None;
        }
    }

    fn pick_color(&mut self, point: Point) {
        let color = [&self.preview, &self.overview]
            .into_iter()
            .flatten()
            .find_map(|preview| preview.color_at(point));
        if let Some(Rgba8([r, g, b, a])) = color
            && a > 0
        {
            self.settings.color = Rgba8([r, g, b, 255]);
        }
    }
}
