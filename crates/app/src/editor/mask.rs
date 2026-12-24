//! The mask of the selected layer: its edges, painting on it, and what goes behind the subject.

use std::sync::Arc;

use document::{
    Document, Filters, Layer, LayerContent, LayerId, ShapeContent, ShapeKind, Transform,
};
use egui::{Ui, collapsing_header::CollapsingState};
use pixels::{PixelBuffer, Rgba8};
use style::section;

use super::{
    Editor, EditorAction, WantedSettings,
    background::has_background,
    tool::Tool,
    widgets::{Change, SliderRow},
};
use crate::language::tr;

/// How far edges can be moved, in pixels.
const MAX_SHIFT: f32 = 20.0;
const MAX_SOFTNESS: f32 = 50.0;
/// The longest side of an image divided by how much a blurred background is blurred.
const BACKDROP_BLUR: f32 = 80.0;

impl Editor {
    pub(super) fn show_mask_section(
        &mut self,
        ui: &mut Ui,
        layer: &Layer,
        actions: &mut Vec<EditorAction>,
    ) {
        let title = tr("Mask");
        let has_mask = layer.mask.is_some();
        let is_wanted = self.wanted_settings == Some(WantedSettings::Mask);
        if is_wanted {
            self.wanted_settings = None;
            let id = ui.scope_id().with(title);
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
            state.set_open(true);
            state.store(ui.ctx());
        }
        let top = ui.cursor().min;
        section(ui, title, has_mask, has_mask, |ui| {
            self.show_mask(ui, layer, actions);
        });
        if is_wanted {
            let area = egui::Rect::from_min_size(top, egui::vec2(1.0, ui.clip_rect().height()));
            ui.scroll_to_rect(area, Some(egui::Align::Min));
        }
    }

    fn show_mask(&mut self, ui: &mut Ui, layer: &Layer, actions: &mut Vec<EditorAction>) {
        let id = layer.id();
        let Some(mask) = &layer.mask else {
            self.show_new_mask(ui, layer);
            return;
        };
        let mut enabled = mask.enabled;
        style::toggle(ui, &mut enabled, tr("Use the mask"))
            .on_hover_text(tr("Turn off to compare"));
        if enabled != mask.enabled {
            self.edit_layer(id, |layer| {
                if let Some(mask) = &mut layer.mask {
                    mask.enabled = enabled;
                }
            });
        }
        if mask.shape.is_some() {
            self.show_edges(ui, id, mask.edges);
        }

        style::toggle(
            ui,
            &mut self.paints_mask,
            tr("Brush and eraser change the mask"),
        )
        .on_hover_text(tr("Turn off to paint on the layer itself"));
        ui.horizontal_wrapped(|ui| {
            let hint = tr("Paint over what should be visible again");
            if ui.button(tr("Bring back")).on_hover_text(hint).clicked() {
                self.paint_mask_with(Tool::Brush);
            }
            let hint = tr("Paint over what should disappear");
            if ui.button(tr("Hide more")).on_hover_text(hint).clicked() {
                self.paint_mask_with(Tool::Eraser);
            }
        });

        ui.label(tr("New background"));
        ui.horizontal_wrapped(|ui| {
            let hint = tr("Adds a layer in one color below this one");
            if ui.button(tr("Color")).on_hover_text(hint).clicked() {
                self.add_color_background(id);
            }
            let hint = tr("Adds a blurred copy of the old background below this layer");
            if has_background(layer) && ui.button(tr("Blurred")).on_hover_text(hint).clicked() {
                self.worker.guess_backdrop(layer.clone());
            }
            let hint = tr("Adds an image that fills the canvas below this layer");
            if ui.button(tr("Image…")).on_hover_text(hint).clicked() {
                actions.push(EditorAction::PickBackground(id));
            }
        });

        ui.label(tr("Start over"));
        ui.horizontal_wrapped(|ui| {
            let hint = tr("Start over with everything hidden");
            if ui.button(tr("Hide all")).on_hover_text(hint).clicked() {
                self.reset_mask(id, true);
            }
            let hint = tr("Start over with everything visible");
            if ui.button(tr("Show all")).on_hover_text(hint).clicked() {
                self.reset_mask(id, false);
            }
            let hint = tr("Everything becomes visible again");
            if ui.button(tr("Remove")).on_hover_text(hint).clicked() {
                self.paints_mask = false;
                self.edit_layer(id, |layer| layer.mask = None);
            }
        });
    }

    fn show_new_mask(&mut self, ui: &mut Ui, layer: &Layer) {
        ui.weak(tr("Hides parts of the layer without deleting them."));
        let (text, hint) = if self.selection.is_some() {
            (
                tr("Mask from selection"),
                tr("Only the selected area stays visible"),
            )
        } else {
            (
                tr("Add mask"),
                tr("Then paint with the eraser to hide and with the brush to show"),
            )
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button(text).on_hover_text(hint).clicked() {
                self.add_mask(layer.id());
            }
            let hint = tr("Makes a mask that shows only the subject");
            let can_remove = has_background(layer);
            if can_remove
                && ui
                    .button(tr("Remove background…"))
                    .on_hover_text(hint)
                    .clicked()
            {
                self.open_background_removal();
            }
        });
    }

    fn show_edges(&mut self, ui: &mut Ui, id: LayerId, before: document::MaskEdges) {
        let mut edges = before;
        let hint = tr("Moves the edge inward to cut off leftovers, or outward to show more");
        let shift = SliderRow {
            min: -MAX_SHIFT,
            suffix: "",
            logarithmic: None,
            ..SliderRow::length(tr("Edge"), hint, MAX_SHIFT, 0.0)
        };
        let shift = shift.show(ui, &mut edges.shift);
        let hint = tr("Fades the edge out");
        let softness = SliderRow::length(tr("Softness"), hint, MAX_SOFTNESS, 0.0);
        let softness = softness.show(ui, &mut edges.softness);
        let hint = tr("Removes the colors of the old background from hair and soft edges");
        let clean = style::toggle(ui, &mut edges.cleans_colors, tr("Clean edge colors"));
        let clean = Change::once(clean.on_hover_text(hint).changed());
        self.apply(shift.or(softness).or(clean), id, "mask edges", |layer| {
            if let Some(mask) = &mut layer.mask {
                mask.edges = edges;
            }
        });
    }

    fn paint_mask_with(&mut self, tool: Tool) {
        self.paints_mask = true;
        self.set_tool(tool);
    }

    fn reset_mask(&mut self, id: LayerId, starts_hidden: bool) {
        self.edit_layer(id, |layer| {
            if let Some(mask) = &mut layer.mask {
                mask.strokes.clear();
                mask.shape = None;
                mask.starts_hidden = starts_hidden;
            }
        });
    }

    /// The layer whose hidden parts are shown, because the brush can bring them back.
    pub(super) fn revealed_layer(&self) -> Option<LayerId> {
        let layer = self.selected_layer()?;
        let is_masked = layer.mask.as_ref().is_some_and(|mask| mask.enabled);
        let paints = self.tool == Tool::Brush && self.paints_mask;
        (self.reveals_hidden && paints && is_masked).then(|| layer.id())
    }

    fn add_color_background(&mut self, id: LayerId) {
        let content = LayerContent::Shape(ShapeContent {
            kind: ShapeKind::Rectangle,
            size: self.document().canvas(),
            color: Rgba8([255; 4]),
            stroke_width: None,
            corner_radius: 0.0,
        });
        let new = self.edit(|document| add_below(document, id, tr("Background"), content));
        // Its color is what comes next.
        self.select_layer(Some(new));
        self.set_tool(Tool::Move);
        self.wanted_settings = Some(WantedSettings::Content);
    }

    pub(super) fn add_blurred_background(&mut self, id: LayerId, image: PixelBuffer) {
        let Some(layer) = self.document().layer(id) else {
            return;
        };
        let transform = layer.transform;
        let size = image.size();
        let blur = size.width.max(size.height) as f32 / BACKDROP_BLUR;
        let content = LayerContent::Image(Arc::new(image));
        self.edit(|document| {
            let new = add_below(document, id, tr("Blurred background"), content);
            if let Some(layer) = document.layer_mut(new) {
                layer.transform = transform;
                layer.filters = Filters {
                    blur: blur.min(100.0).round(),
                    ..Filters::default()
                };
            }
        });
    }

    pub fn add_background_image(&mut self, id: LayerId, name: &str, image: Arc<PixelBuffer>) {
        let canvas = self.document().canvas();
        let size = image.size();
        let scale = (canvas.width as f32 / size.width as f32)
            .max(canvas.height as f32 / size.height as f32);
        let new = self.edit(|document| {
            let new = add_below(document, id, name, LayerContent::Image(image));
            if let Some(layer) = document.layer_mut(new) {
                layer.transform = Transform {
                    scale_x: scale,
                    scale_y: scale,
                    ..layer.transform
                };
            }
            new
        });
        self.select_layer(Some(new));
        self.set_tool(Tool::Move);
    }
}

/// Puts a new layer below another one, in the center of the canvas.
fn add_below(document: &mut Document, id: LayerId, name: &str, content: LayerContent) -> LayerId {
    let new = document.add_layer(name, content);
    if let Some(index) = document.index_of(id) {
        document.move_layer(new, index);
    }
    new
}
