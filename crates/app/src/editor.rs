//! The layer editor. Nothing here runs or loads until the user opens it.

mod canvas;
mod dialog;
mod geometry;
mod keys;
mod panels;
mod selection;
mod tones;
mod tool;
mod worker;

use std::{collections::HashMap, io, path::PathBuf, sync::Arc};

use codec::Metadata;
use document::{Document, EditKey, History, Layer, LayerContent, LayerId, Mask, Point, Retouch};
use pixels::{PixelBuffer, Rgba8, Size};
use render::Renderer;

use crate::language::tr;
use crate::tf;
use crate::view::View;
use canvas::Drag;
use dialog::EditorDialog;
use geometry::Area;
use selection::Selection;
use tones::Channel;
use tool::{Tool, ToolSettings};
use worker::{Preview, PreviewWorker};

pub use tool::ExportSettings;
pub use worker::WorkerEvent;

/// Sharpest preview that is worth composing, relative to the canvas.
const PREVIEW_SCALES: [f32; 4] = [0.125, 0.25, 0.5, 1.0];

/// Things the editor needs the app to do, because they involve files or the clipboard.
#[derive(Clone, Debug)]
pub enum EditorAction {
    Close(Close),
    SaveProject {
        choose_path: bool,
        /// What to do once it is saved.
        close: Option<Close>,
    },
    Export(ExportSettings),
    AddImages,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Go back to viewing.
    Editor,
    App,
}

/// What an editor starts from.
#[derive(Debug)]
pub struct EditorSource {
    pub name: String,
    pub document: Document,
    /// Set when this was opened from a project file.
    pub project_path: Option<PathBuf>,
    pub metadata: Metadata,
}

pub struct Editor {
    pub name: String,
    pub project_path: Option<PathBuf>,
    pub metadata: Metadata,
    history: History,
    saved: Document,
    /// Goes up with every change, so results can be matched to the document they belong to.
    revision: u64,
    requested: Option<(u64, f32)>,
    worker: PreviewWorker,
    preview: Option<Preview>,
    content_sizes: HashMap<LayerId, Size>,
    fonts: Vec<String>,
    view: View,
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
    drag: Option<Drag>,
    crop: Option<Area>,
    straighten: f32,
    guides: (Option<f32>, Option<f32>),
    dialog: Option<EditorDialog>,
    /// Where the last copied area came from, so that pasting puts it back in place.
    copied_from: Option<Area>,
    renaming: Option<(LayerId, String)>,
    /// Set when new text should be ready to be typed.
    focus_text: bool,
}

impl Editor {
    pub fn new(
        source: EditorSource,
        renderer: Arc<Renderer>,
        report: impl Fn(WorkerEvent) + Send + 'static,
    ) -> io::Result<Self> {
        Ok(Self {
            name: source.name,
            project_path: source.project_path,
            metadata: source.metadata,
            selected: source.document.layers().last().map(Layer::id),
            saved: source.document.clone(),
            history: History::new(source.document),
            revision: 0,
            requested: None,
            worker: PreviewWorker::start(renderer, report)?,
            preview: None,
            content_sizes: HashMap::new(),
            fonts: Vec::new(),
            // Replaced once the space for the canvas is known.
            view: View::new(Size::new(1, 1), [1.0, 1.0]),
            canvas_rect: egui::Rect::NOTHING,
            pixels_per_point: 1.0,
            selection: None,
            clone_source: None,
            curve_channel: Channel::default(),
            curve_point: None,
            tool: Tool::Move,
            settings: ToolSettings::default(),
            export: ExportSettings::default(),
            paints_mask: false,
            drag: None,
            crop: None,
            straighten: 0.0,
            guides: (None, None),
            dialog: None,
            copied_from: None,
            renaming: None,
            focus_text: false,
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
            WorkerEvent::Preview(preview) => {
                self.content_sizes.clone_from(&preview.content_sizes);
                self.preview = Some(*preview);
                None
            }
            WorkerEvent::Selected(outlines) => {
                self.selection = Selection::from_outlines(outlines);
                None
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

    pub fn add_image(&mut self, name: &str, image: Arc<PixelBuffer>) {
        let size = image.size();
        let place = self.copied_from.filter(|area| area.size() == size);
        let canvas = self.document().canvas();
        let id = self.edit(|document| {
            let id = document.add_layer(name, LayerContent::Image(image));
            if let Some(layer) = document.layer_mut(id) {
                if let Some(area) = place {
                    layer.transform.center = area.center();
                }
                // Large images are shrunk to fit; nobody wants to search for the handles.
                let fit = (canvas.width as f32 / size.width as f32)
                    .min(canvas.height as f32 / size.height as f32)
                    .min(1.0);
                layer.transform.scale_x = fit;
                layer.transform.scale_y = fit;
            }
            id
        });
        self.select_layer(Some(id));
        self.set_tool(Tool::Move);
    }

    pub fn copy(&mut self) -> Option<EditorAction> {
        let id = self.selected?;
        let canvas = self.document().canvas();
        let area = self
            .selection
            .as_ref()
            .map_or(Area::whole(canvas), |selection| selection.area)
            .snapped(canvas)?;
        let mut only_layer = self.with_only(&[id]);
        if let Some(Selection { area, shape }) = self.selection.clone() {
            let size = self.content_size(only_layer.layer(id)?)?;
            let layer = only_layer.layer_mut(id)?;
            layer.visible = true;
            let region = area.on_layer(layer, size, shape)?;
            layer.retouches.push(Retouch::Keep(region));
        }
        only_layer.crop(area.min, area.size());
        self.copied_from = Some(area);
        Some(EditorAction::Copy(Box::new(only_layer)))
    }

    fn with_only(&self, ids: &[LayerId]) -> Document {
        let mut document = self.document().clone();
        for layer in self.document().layers() {
            if !ids.contains(&layer.id()) {
                document.remove_layer(layer.id());
            }
        }
        document
    }

    fn merge_down(&mut self) -> Option<EditorAction> {
        let index = self.document().index_of(self.selected?)?;
        let below = self.document().layers().get(index.checked_sub(1)?)?.id();
        let ids = vec![below, self.selected?];
        Some(EditorAction::Merge(Box::new(self.with_only(&ids)), ids))
    }

    /// Applies a finished merge, unless its layers have changed in the meantime.
    pub fn finish_merge(&mut self, before: &Document, ids: &[LayerId], image: Arc<PixelBuffer>) {
        if self.with_only(ids) != *before {
            return;
        }
        let name = ids
            .first()
            .and_then(|id| self.document().layer(*id))
            .map_or_else(String::new, |layer| layer.name.clone());
        let merged = self.edit(|document| document.merge_layers(ids, &name, image));
        self.select_layer(merged);
    }

    pub fn cut(&mut self) -> Option<EditorAction> {
        let action = self.copy();
        if action.is_some() {
            self.delete();
        }
        action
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
        self.revision += 1;
        let key = EditKey {
            layer: Some(layer),
            what,
        };
        self.history.edit_continuously(key, |document| {
            if let Some(layer) = document.layer_mut(layer) {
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

    /// Clears the selected area, or deletes the layer if nothing is selected on it.
    fn delete(&mut self) {
        let Some(id) = self.selected else { return };
        let region = self
            .selection
            .clone()
            .and_then(|Selection { area, shape }| {
                let layer = self.document().layer(id)?;
                area.on_layer(layer, self.content_size(layer)?, shape)
            });
        match region {
            Some(region) => self.edit(|document| {
                if let Some(layer) = document.layer_mut(id) {
                    layer.retouches.push(Retouch::Clear(region));
                }
            }),
            None if self.selection.is_none() => self.delete_layer(),
            None => {}
        }
    }

    fn delete_layer(&mut self) {
        let Some(id) = self.selected else { return };
        let index = self.document().index_of(id).unwrap_or(0);
        self.edit(|document| document.remove_layer(id));
        let layers = self.document().layers();
        let next = layers.get(index.saturating_sub(1)).map(Layer::id);
        self.select_layer(next);
    }

    fn duplicate(&mut self) {
        if let Some(id) = self.selected {
            let copy = self.edit(|document| document.duplicate_layer(id));
            self.select_layer(copy.or(Some(id)));
        }
    }

    /// `step` is positive for up, toward the viewer.
    fn move_selected(&mut self, step: isize) {
        let Some((id, index)) = self
            .selected
            .and_then(|id| Some((id, self.document().index_of(id)?)))
        else {
            return;
        };
        let top = self.document().layers().len() - 1;
        let target = index.saturating_add_signed(step).min(top);
        if target != index {
            self.edit(|document| document.move_layer(id, target));
        }
    }

    fn add_paint_layer(&mut self) {
        let size = self.document().canvas();
        let id = self.edit(|document| document.add_layer(tr("Paint"), LayerContent::Paint(size)));
        self.select_layer(Some(id));
    }

    fn add_mask(&mut self, id: LayerId) {
        self.edit(|document| {
            if let Some(layer) = document.layer_mut(id) {
                layer.mask = Some(Mask {
                    enabled: true,
                    ..Mask::default()
                });
            }
        });
        self.paints_mask = true;
        if !matches!(self.tool, Tool::Brush | Tool::Eraser) {
            // Hiding is what a fresh mask is for.
            self.set_tool(Tool::Eraser);
        }
    }

    fn apply_crop(&mut self) {
        let canvas = self.document().canvas();
        let Some(area) = self.crop.and_then(|area| area.snapped(canvas)) else {
            return;
        };
        let straighten = self.straighten.to_radians();
        self.edit(|document| {
            if straighten != 0.0 {
                document.straighten(straighten);
            }
            document.crop(area.min, area.size());
        });
        self.selection = None;
        self.set_tool(Tool::Move);
    }

    fn invert_selection(&mut self) {
        let canvas = self.document().canvas();
        self.selection = match &self.selection {
            Some(selection) => selection.inverted(canvas),
            None => Some(Selection {
                area: Area::whole(canvas),
                shape: document::RegionShape::Rectangle,
            }),
        };
    }

    fn crop_to_selection(&mut self) {
        let canvas = self.document().canvas();
        if let Some(area) = self
            .selection
            .as_ref()
            .and_then(|selection| selection.area.snapped(canvas))
        {
            self.edit(|document| document.crop(area.min, area.size()));
            self.selection = None;
        }
    }

    fn pick_color(&mut self, point: Point) {
        let canvas = self.document().canvas();
        let Some(preview) = &self.preview else { return };
        let size = preview.pixels.size();
        let x = (point.x / canvas.width as f32 * size.width as f32).floor();
        let y = (point.y / canvas.height as f32 * size.height as f32).floor();
        if x >= 0.0
            && y >= 0.0
            && let Some(Rgba8([r, g, b, a])) = preview.pixels.get(x as u32, y as u32)
            && a > 0
        {
            self.settings.color = Rgba8([r, g, b, 255]);
        }
    }

    /// Asks for a new preview if the document or the zoom level calls for one.
    fn update_preview(&mut self) {
        let needed = self.view.scale();
        let scale = PREVIEW_SCALES
            .into_iter()
            .find(|scale| *scale >= needed)
            .unwrap_or(1.0);
        if self.requested != Some((self.revision, scale)) {
            self.requested = Some((self.revision, scale));
            let mut document = self.document().clone();
            if self.crop.is_some() && self.straighten != 0.0 {
                document.straighten(self.straighten.to_radians());
            }
            self.worker.request(document, scale);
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
}
