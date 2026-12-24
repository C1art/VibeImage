//! What the editor's buttons, menus and shortcuts do to layers, the canvas and the selection.

use std::sync::Arc;

use document::{
    Document, FlipAxis, Layer, LayerContent, LayerId, Levels, Mask, Obscure, Region, Retouch,
};
use pixels::{PixelBuffer, QuarterTurn};

use super::{
    Editor, EditorAction,
    geometry::{Area, bounds},
    selection::Selection,
    tool::Tool,
};
use crate::language::tr;
use crate::tf;

/// Where a layer goes along one axis of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObscureKind {
    Pixelate,
    Blur,
}

impl Editor {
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
        let mut document = self.with_only(&[id]);
        document.layer_mut(id)?.visible = true;
        self.copy_from(document)
    }

    /// Copies what is visible, whatever layer it is on.
    pub(super) fn copy_visible(&mut self) -> Option<EditorAction> {
        self.copy_from(self.document().clone())
    }

    fn copy_from(&mut self, mut document: Document) -> Option<EditorAction> {
        let canvas = document.canvas();
        let area = self
            .selection
            .as_ref()
            .map_or(Area::whole(canvas), |selection| selection.area)
            .snapped(canvas)?;
        if let Some(Selection { area, shape }) = &self.selection {
            let ids: Vec<LayerId> = document.layers().iter().map(Layer::id).collect();
            for id in ids {
                let size = self.content_size(document.layer(id)?)?;
                let layer = document.layer_mut(id)?;
                let region = area.on_layer(layer, size, shape.clone())?;
                layer.retouches.push(Retouch::Keep(region));
            }
        }
        document.crop(area.min, area.size());
        self.copied_from = Some(area);
        Some(EditorAction::Copy(Box::new(document)))
    }

    pub fn cut(&mut self) -> Option<EditorAction> {
        let action = self.copy();
        if action.is_some() {
            self.delete();
        }
        action
    }

    pub(super) fn with_only(&self, ids: &[LayerId]) -> Document {
        let mut document = self.document().clone();
        for layer in self.document().layers() {
            if !ids.contains(&layer.id()) {
                document.remove_layer(layer.id());
            }
        }
        document
    }

    pub(super) fn merge_down(&mut self) -> Option<EditorAction> {
        let index = self.document().index_of(self.selected?)?;
        let below = self.document().layers().get(index.checked_sub(1)?)?.id();
        Some(self.merge(vec![below, self.selected?]))
    }

    pub(super) fn merge_all(&mut self) -> EditorAction {
        let ids = self.document().layers().iter().map(Layer::id).collect();
        self.merge(ids)
    }

    fn merge(&self, ids: Vec<LayerId>) -> EditorAction {
        EditorAction::Merge(Box::new(self.with_only(&ids)), ids)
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

    /// The selection in the pixels of the selected layer.
    pub(super) fn selected_region(&self) -> Option<Region> {
        let Selection { area, shape } = self.selection.clone()?;
        let layer = self.selected_layer()?;
        area.on_layer(layer, self.content_size(layer)?, shape)
    }

    /// Clears the selected area, or deletes the layer if nothing is selected on it.
    pub(super) fn delete(&mut self) {
        if self.selection.is_none() {
            self.delete_layer();
        } else if let Some(region) = self.selected_region() {
            self.retouch(Retouch::Clear(region));
        }
    }

    pub(super) fn fill_selection(&mut self) {
        let color = self.settings.color;
        if let Some(region) = self.selected_region() {
            self.retouch(Retouch::Fill { region, color });
        }
    }

    /// Makes the selected area unrecognizable.
    pub(super) fn obscure_selection(&mut self, kind: ObscureKind) {
        let Some(region) = self.selected_region() else {
            return;
        };
        let [a, b, c, _] = region.corners;
        // Coarse enough that letters can't be made out, whatever their size.
        let side = a.distance(b).min(b.distance(c));
        let how = match kind {
            ObscureKind::Pixelate => Obscure::Pixelate((side / 6.0).max(8.0)),
            ObscureKind::Blur => Obscure::Blur((side / 6.0).max(6.0)),
        };
        self.retouch(Retouch::Obscure { region, how });
    }

    fn retouch(&mut self, retouch: Retouch) {
        if let Some(id) = self.selected {
            self.edit_layer(id, |layer| layer.retouches.push(retouch));
        }
    }

    pub(super) fn delete_layer(&mut self) {
        let Some(id) = self.selected else { return };
        let index = self.document().index_of(id).unwrap_or(0);
        self.edit(|document| document.remove_layer(id));
        let layers = self.document().layers();
        let next = layers.get(index.saturating_sub(1)).map(Layer::id);
        self.select_layer(next);
    }

    pub(super) fn duplicate(&mut self) {
        if let Some(layer) = self.selected_layer() {
            let (id, name) = (layer.id(), tf!("{name} copy", name = layer.name));
            let copy = self.edit(|document| document.duplicate_layer(id, &name));
            self.select_layer(copy.or(Some(id)));
        }
    }

    /// `step` is positive for up, toward the viewer.
    pub(super) fn move_selected(&mut self, step: isize) {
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

    pub(super) fn add_paint_layer(&mut self) {
        let size = self.document().canvas();
        let id = self.edit(|document| document.add_layer(tr("Paint"), LayerContent::Paint(size)));
        self.select_layer(Some(id));
    }

    pub(super) fn add_mask(&mut self, id: LayerId) {
        // What is selected stays visible, as in other editors.
        let selection = self.selection.clone();
        let region = selection.and_then(|_| self.selected_region());
        self.edit_layer(id, |layer| {
            layer.mask = Some(Mask {
                enabled: true,
                ..Mask::default()
            });
            if let Some(region) = region {
                layer.mask = Some(Mask {
                    enabled: true,
                    starts_hidden: true,
                    strokes: vec![Arc::new(covering_stroke(region))],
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

    pub(super) fn align(&mut self, align: Align) {
        let canvas = self.document().canvas();
        let Some(layer) = self.selected_layer() else {
            return;
        };
        let (id, Some(size)) = (layer.id(), self.content_size(layer)) else {
            return;
        };
        let area = bounds(layer.transform, size);
        let (width, height) = (canvas.width as f32, canvas.height as f32);
        let (dx, dy) = match align {
            Align::Left => (-area.min.x, 0.0),
            Align::Center => (width / 2.0 - area.center().x, 0.0),
            Align::Right => (width - area.max.x, 0.0),
            Align::Top => (0.0, -area.min.y),
            Align::Middle => (0.0, height / 2.0 - area.center().y),
            Align::Bottom => (0.0, height - area.max.y),
        };
        self.edit_layer(id, |layer| {
            layer.transform.center.x += dx;
            layer.transform.center.y += dy;
        });
    }

    pub(super) fn apply_crop(&mut self) {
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

    pub(super) fn invert_selection(&mut self) {
        let canvas = self.document().canvas();
        self.selection = match &self.selection {
            Some(selection) => selection.inverted(canvas),
            None => Some(Selection::all(canvas)),
        };
    }

    pub(super) fn crop_to_selection(&mut self) {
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

    /// Makes the canvas just large enough for all visible layers.
    pub(super) fn fit_canvas(&mut self) {
        let areas = self
            .document()
            .layers()
            .iter()
            .filter(|layer| layer.visible)
            .filter_map(|layer| Some(bounds(layer.transform, self.content_size(layer)?)));
        let Some(area) = areas.reduce(|a, b| Area {
            min: document::Point::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            max: document::Point::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        }) else {
            return;
        };
        let area = Area {
            min: document::Point::new(area.min.x.round(), area.min.y.round()),
            max: document::Point::new(area.max.x.round(), area.max.y.round()),
        };
        if Document::allows(area.size()) {
            self.edit(|document| document.crop(area.min, area.size()));
        }
    }

    pub(super) fn rotate_canvas(&mut self, turn: QuarterTurn) {
        self.edit(|document| document.rotate(turn));
        self.selection = None;
    }

    pub(super) fn flip_canvas(&mut self, axis: FlipAxis) {
        self.edit(|document| document.flip(axis));
        self.selection = None;
    }

    /// Asks for levels that make the darkest color black and the brightest one white.
    pub(super) fn request_auto_levels(&self, layer: &Layer) {
        self.worker.measure_tones(layer.clone());
    }

    pub(super) fn finish_auto_levels(&mut self, id: LayerId, (black, white): (f32, f32)) {
        self.edit_layer(id, |layer| {
            layer.levels = Levels {
                black,
                white,
                ..Levels::default()
            };
        });
    }
}

/// Paints exactly the region.
fn covering_stroke(region: Region) -> document::Stroke {
    let [a, _, c, _] = region.corners;
    let center = document::Point::new((a.x + c.x) / 2.0, (a.y + c.y) / 2.0);
    let farthest = region
        .corners
        .iter()
        .map(|corner| center.distance(*corner))
        .fold(1.0, f32::max);
    document::Stroke {
        mode: document::StrokeMode::Paint,
        points: vec![center],
        diameter: farthest * 2.5,
        hardness: 1.0,
        color: pixels::Rgba8([0, 0, 0, 255]),
        clip: Some(region),
    }
}
