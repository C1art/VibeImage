//! The view of the canvas, and pointer input on it.

use document::{LayerId, Point, RegionShape, Transform};
use egui::{PointerButton, Pos2, Response, Sense, Ui};
use pixels::Size;
use render::GpuImage;

use super::{
    CloneSource, Editor,
    geometry::{
        Area, Handle, SCALE_HANDLES, area_with_aspect, bounds, contains, drag_handle,
        handle_position, resize_area, snap,
    },
    selection::{Combine, Selection},
    tool::{ASPECTS, Selector, Tool},
    worker::{Preview, WandRequest},
};
use crate::view::{Placement, View};

/// In logical points.
const HANDLE_REACH: f32 = 9.0;
/// Keeps the handles of a layer that fills the canvas reachable.
const FIT_MARGIN: f32 = 36.0;
pub const ROTATE_DISTANCE: f32 = 26.0;
const SNAP_DISTANCE: f32 = 6.0;
/// Sides that appear shorter have no handle in their middle, so the layer itself stays reachable.
const SHORT_SIDE: f32 = 36.0;

/// What the pointer is currently doing. Positions are on the canvas.
#[derive(Clone, Debug)]
pub enum Drag {
    Pan,
    Move {
        start: Transform,
        grab: Point,
    },
    Handle {
        start: Transform,
        handle: Handle,
    },
    Select {
        anchor: Point,
        before: Option<Selection>,
        combine: Combine,
    },
    Freeform {
        points: Vec<Point>,
        before: Option<Selection>,
        combine: Combine,
    },
    MoveSelection {
        start: Selection,
        grab: Point,
    },
    Stroke {
        points: Vec<Point>,
    },
    Shape {
        anchor: Point,
        id: LayerId,
    },
    CropHandle {
        start: Area,
        handle: (f32, f32),
    },
    CropMove {
        start: Area,
        grab: Point,
    },
}

/// Modifier keys while the pointer is used.
#[derive(Clone, Copy, Debug)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

impl Editor {
    /// The previews from back to front, and how to place them in the window.
    pub fn canvas_images(&self) -> impl Iterator<Item = (&GpuImage, Placement, f32)> {
        let is_whole = self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.image.size() == preview.scaled_canvas);
        let overview = self.overview.as_ref().filter(|_| !is_whole);
        [overview, self.preview.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|preview| self.placed(preview))
    }

    fn placed<'a>(&self, preview: &'a Preview) -> Option<(&'a GpuImage, Placement, f32)> {
        // A preview of the canvas before its size changed stays until there is a new one.
        let view = [Some(&self.view), self.previous_view.as_ref()]
            .into_iter()
            .flatten()
            .find(|view| view.image() == preview.canvas)?;
        let mut placement = view.placement();
        let (canvas, scaled) = (preview.canvas, preview.scaled_canvas);
        let (x, y) = (
            canvas.width as f32 / scaled.width as f32,
            canvas.height as f32 / scaled.height as f32,
        );
        placement.axis_x = placement.axis_x.map(|component| component * x);
        placement.axis_y = placement.axis_y.map(|component| component * y);
        let (left, top) = (preview.area.left as f32, preview.area.top as f32);
        let corner = [self.canvas_rect.min.x, self.canvas_rect.min.y];
        for axis in 0..2 {
            placement.origin[axis] += placement.axis_x[axis] * left
                + placement.axis_y[axis] * top
                + (corner[axis] * self.pixels_per_point).round();
        }
        Some((&preview.image, placement, view.scale()))
    }

    pub(super) fn show_canvas(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        self.canvas_rect = rect;
        self.pixels_per_point = ui.ctx().pixels_per_point();
        let viewport = [
            (rect.width() * self.pixels_per_point).max(1.0),
            (rect.height() * self.pixels_per_point).max(1.0),
        ];
        let canvas = self.document().canvas();
        if self.view.image() == canvas {
            self.view.set_viewport(viewport);
        } else {
            let view = View::new(canvas, viewport).with_margin(FIT_MARGIN * self.pixels_per_point);
            self.previous_view = Some(std::mem::replace(&mut self.view, view));
            // Places on the old canvas mean nothing on the new one.
            self.selection = None;
            self.crop = self.crop.map(|_| Area::whole(canvas));
            self.stroke_end = None;
        }

        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        self.zoom_with_wheel(ui, &response);
        self.handle_pointer(ui, &response);
        self.paint_overlay(ui, &response);
        self.update_preview();
    }

    fn zoom_with_wheel(&mut self, ui: &Ui, response: &Response) {
        let Some(position) = response.hover_pos() else {
            return;
        };
        let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta().y, input.zoom_delta()));
        let factor = zoom * (scroll / 200.0).exp();
        if factor != 1.0 {
            self.view.zoom_by(factor, self.in_view(position));
        }
    }

    fn in_view(&self, position: Pos2) -> [f32; 2] {
        let offset = (position - self.canvas_rect.min) * self.pixels_per_point;
        [offset.x, offset.y]
    }

    pub(super) fn to_canvas(&self, position: Pos2) -> Point {
        let [x, y] = self.in_view(position);
        let Placement { origin, .. } = self.view.placement();
        let scale = self.view.scale();
        Point::new((x - origin[0]) / scale, (y - origin[1]) / scale)
    }

    pub(super) fn to_screen(&self, point: Point) -> Pos2 {
        let Placement { origin, .. } = self.view.placement();
        let scale = self.view.scale();
        let offset = egui::vec2(origin[0] + point.x * scale, origin[1] + point.y * scale);
        self.canvas_rect.min + offset / self.pixels_per_point
    }

    /// Canvas pixels per logical point.
    pub(super) fn canvas_per_point(&self) -> f32 {
        self.pixels_per_point / self.view.scale()
    }

    fn handle_pointer(&mut self, ui: &Ui, response: &Response) {
        let Some(position) = response.interact_pointer_pos().or(response.hover_pos()) else {
            return;
        };
        let pointer = self.to_canvas(position);
        let (space, modifiers) = ui.input(|input| {
            let modifiers = Modifiers {
                shift: input.modifiers.shift,
                control: input.modifiers.command,
                alt: input.modifiers.alt,
            };
            (input.key_down(egui::Key::Space), modifiers)
        });

        let pans = response.drag_started_by(PointerButton::Middle)
            || (response.drag_started_by(PointerButton::Primary)
                && (space || self.tool == Tool::Hand));
        if pans {
            self.drag = Some(Drag::Pan);
        } else if response.drag_started_by(PointerButton::Primary) {
            // The drag is only recognized after a few points of movement.
            let origin = ui
                .input(|input| input.pointer.press_origin())
                .unwrap_or(position);
            self.drag_revision = self.revision;
            self.start_drag(self.to_canvas(origin), modifiers);
        } else if response.double_clicked() && self.tool == Tool::Move {
            self.focus_text = self.text_layer_at(pointer).is_some();
        } else if response.clicked() && !space {
            self.click(pointer, modifiers);
        }

        // The frame that ends a drag can bring its last movement.
        if response.dragged() || response.drag_stopped() {
            if matches!(self.drag, Some(Drag::Pan)) {
                let delta = response.drag_delta() * self.pixels_per_point;
                self.view.pan([delta.x, delta.y]);
            } else {
                if matches!(self.drag, Some(Drag::Stroke { .. } | Drag::Freeform { .. })) {
                    // The pointer can move several times per frame; curves need all of it.
                    let passed: Vec<Pos2> = ui.input(|input| {
                        let moves = input.events.iter().filter_map(|event| match event {
                            egui::Event::PointerMoved(position) => Some(*position),
                            _ => None,
                        });
                        moves.collect()
                    });
                    self.add_stroke_points(&passed);
                }
                self.continue_drag(pointer, modifiers);
            }
        }
        if response.drag_stopped() {
            self.end_drag();
        }
        if response.hovered() || self.drag.is_some() {
            ui.ctx().set_cursor_icon(self.cursor(pointer, space));
        }
    }

    fn click(&mut self, pointer: Point, modifiers: Modifiers) {
        let combine = Combine::from_modifiers(modifiers.shift, modifiers.alt);
        match self.tool {
            Tool::Move => {
                let hit = self.layer_at(pointer);
                self.select_layer(hit);
            }
            Tool::Select if self.settings.selector == Selector::Wand => {
                self.select_similar(pointer, combine);
            }
            Tool::Select => {
                if combine == Combine::Replace {
                    self.selection = None;
                }
            }
            Tool::Clone if modifiers.alt || self.clone_source.is_none() => {
                self.clone_source = Some(CloneSource::Place(pointer));
            }
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => {
                self.start_drag(pointer, modifiers);
                self.end_drag();
            }
            Tool::Text => match self.text_layer_at(pointer) {
                Some(id) => {
                    self.select_layer(Some(id));
                    self.focus_text = true;
                }
                None => self.add_text(pointer),
            },
            Tool::Picker => self.pick_color(pointer),
            Tool::Shape => self.add_default_shape(pointer),
            Tool::Crop | Tool::Hand => {}
        }
    }

    fn start_drag(&mut self, pointer: Point, modifiers: Modifiers) {
        self.drag = match self.tool {
            Tool::Move => self.start_move(pointer),
            Tool::Select => self.start_selection(pointer, modifiers),
            Tool::Brush if modifiers.alt => {
                self.pick_color(pointer);
                None
            }
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => {
                self.start_stroke(pointer, modifiers.shift)
            }
            Tool::Shape => {
                let id = self.add_shape(pointer);
                Some(Drag::Shape {
                    anchor: pointer,
                    id,
                })
            }
            Tool::Crop => self.start_crop(pointer),
            Tool::Picker => {
                self.pick_color(pointer);
                None
            }
            Tool::Text | Tool::Hand => None,
        };
    }

    /// Undoes what the current drag has done so far. `false` if there is none.
    pub(super) fn cancel_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.guides = (None, None);
        self.finish_edit();
        match drag {
            Drag::Pan => {}
            Drag::Select { before, .. } | Drag::Freeform { before, .. } => self.selection = before,
            Drag::MoveSelection { start, .. } => self.selection = Some(start),
            Drag::CropHandle { start, .. } | Drag::CropMove { start, .. } => {
                self.crop = Some(start);
            }
            Drag::Move { .. } | Drag::Handle { .. } | Drag::Stroke { .. } | Drag::Shape { .. } => {
                if self.revision != self.drag_revision {
                    self.undo();
                }
            }
        }
        true
    }

    fn start_move(&mut self, pointer: Point) -> Option<Drag> {
        if let Some(layer) = self.selected_layer()
            && let Some(size) = self.content_size(layer)
        {
            let start = layer.transform;
            if let Some(handle) = self.handle_at(start, size, pointer) {
                return Some(Drag::Handle { start, handle });
            }
            if contains(start.to_canvas(size), size, pointer) {
                return Some(Drag::Move {
                    start,
                    grab: pointer,
                });
            }
        }
        let hit = self.layer_at(pointer)?;
        self.select_layer(Some(hit));
        Some(Drag::Move {
            start: self.selected_layer()?.transform,
            grab: pointer,
        })
    }

    fn start_selection(&mut self, pointer: Point, modifiers: Modifiers) -> Option<Drag> {
        let combine = Combine::from_modifiers(modifiers.shift, modifiers.alt);
        if combine == Combine::Replace
            && let Some(selection) = &self.selection
            && selection.contains(pointer)
        {
            return Some(Drag::MoveSelection {
                start: selection.clone(),
                grab: pointer,
            });
        }
        let before = self.selection.clone();
        match self.settings.selector {
            Selector::Rectangle | Selector::Ellipse => Some(Drag::Select {
                anchor: pointer,
                before,
                combine,
            }),
            Selector::Freeform => Some(Drag::Freeform {
                points: vec![pointer],
                before,
                combine,
            }),
            Selector::Wand => None,
        }
    }

    fn continue_drag(&mut self, pointer: Point, modifiers: Modifiers) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let shift = modifiers.shift;
        let canvas = self.document().canvas();
        match &mut drag {
            Drag::Pan => {}
            Drag::Move { start, grab } => self.drag_layer(*start, *grab, pointer, modifiers),
            Drag::Handle { start, handle } => {
                if let Some(layer) = self.selected_layer()
                    && let Some(size) = self.content_size(layer)
                {
                    let id = layer.id();
                    let transform = drag_handle(*start, size, *handle, pointer, !shift, shift);
                    self.edit_continuously(id, "transform", |layer| layer.transform = transform);
                }
            }
            Drag::Select {
                anchor,
                before,
                combine,
            } => {
                // Shift already means something else when the selection grows.
                let is_regular = shift && *combine != Combine::Add;
                let area = area_with_aspect(*anchor, pointer, is_regular.then_some(1.0));
                let shape = match self.settings.selector {
                    Selector::Ellipse => RegionShape::Ellipse,
                    _ => RegionShape::Rectangle,
                };
                let new = area.snapped(canvas).map(|area| Selection { area, shape });
                self.selection = Selection::combined(before.clone(), new, *combine);
            }
            Drag::Freeform {
                points,
                before,
                combine,
            } => {
                points.push(pointer);
                let new = Selection::from_outlines(vec![points.clone()]);
                self.selection = Selection::combined(before.clone(), new, *combine);
            }
            Drag::MoveSelection { start, grab } => {
                let (dx, dy) = (pointer.x - grab.x, pointer.y - grab.y);
                self.selection = Some(start.moved(dx.round(), dy.round()));
            }
            Drag::Stroke { points } => {
                self.push_stroke_point(points, pointer);
                self.extend_stroke(points);
            }
            Drag::Shape { anchor, id } => self.drag_shape(*id, *anchor, pointer, shift),
            Drag::CropHandle { start, handle } => {
                let aspect = ASPECTS[self.settings.aspect].1.ratio(canvas);
                self.crop = Some(resize_area(*start, *handle, pointer, aspect, canvas));
            }
            Drag::CropMove { start, grab } => {
                let limit = |delta: f32, min: f32, max: f32, side: u32| {
                    delta.clamp(-min, (side as f32 - max).max(-min))
                };
                let dx = limit(pointer.x - grab.x, start.min.x, start.max.x, canvas.width);
                let dy = limit(pointer.y - grab.y, start.min.y, start.max.y, canvas.height);
                self.crop = Some(Area {
                    min: Point::new(start.min.x + dx, start.min.y + dy),
                    max: Point::new(start.max.x + dx, start.max.y + dy),
                });
            }
        }
        self.drag = Some(drag);
    }

    /// Shift keeps the movement straight, Ctrl turns snapping off.
    fn drag_layer(&mut self, start: Transform, grab: Point, pointer: Point, modifiers: Modifiers) {
        let Some(layer) = self.selected_layer() else {
            return;
        };
        let (id, Some(size)) = (layer.id(), self.content_size(layer)) else {
            return;
        };
        let (mut dx, mut dy) = (pointer.x - grab.x, pointer.y - grab.y);
        if modifiers.shift {
            if dx.abs() > dy.abs() {
                dy = 0.0;
            } else {
                dx = 0.0;
            }
        }
        // Whole pixels keep an unscaled image as sharp as it was.
        let mut transform = start;
        transform.center.x += dx.round();
        transform.center.y += dy.round();
        self.guides = (None, None);
        if self.settings.snaps != modifiers.control {
            let tolerance = SNAP_DISTANCE * self.canvas_per_point();
            let targets = self.snap_targets(id);
            let (center, x, y) = snap(transform, size, &targets, tolerance);
            transform.center = center;
            self.guides = (x, y);
        }
        self.edit_continuously(id, "move", |layer| layer.transform = transform);
    }

    /// What the edges and centers of a layer can line up with.
    fn snap_targets(&self, moving: LayerId) -> Vec<Area> {
        let others = self
            .document()
            .layers()
            .iter()
            .filter(|layer| layer.visible && layer.id() != moving)
            .filter_map(|layer| Some(bounds(layer.transform, self.content_size(layer)?)));
        std::iter::once(Area::whole(self.document().canvas()))
            .chain(others)
            .collect()
    }

    fn select_similar(&self, start: Point, combine: Combine) {
        if Area::whole(self.document().canvas()).contains(start) {
            self.worker.select(WandRequest {
                document: self.document().clone(),
                start,
                tolerance: self.settings.tolerance,
                everywhere: self.settings.wand_everywhere,
                combine,
            });
        }
    }

    fn end_drag(&mut self) {
        match self.drag.take() {
            Some(Drag::CropHandle { .. } | Drag::CropMove { .. }) => {
                let canvas = self.document().canvas();
                self.crop = self
                    .crop
                    .and_then(|area| area.snapped(canvas))
                    .or_else(|| Some(Area::whole(canvas)));
            }
            Some(Drag::Shape { .. }) => self.set_tool(Tool::Move),
            Some(Drag::Stroke { points }) => self.stroke_end = points.last().copied(),
            _ => {}
        }
        self.guides = (None, None);
        self.finish_edit();
    }

    fn start_crop(&self, pointer: Point) -> Option<Drag> {
        let start = self.crop?;
        if let Some(handle) = self.crop_handle_at(start, pointer) {
            return Some(Drag::CropHandle { start, handle });
        }
        let canvas = self.document().canvas();
        let is_whole = start == Area::whole(canvas);
        if start.contains(pointer) && !is_whole {
            return Some(Drag::CropMove {
                start,
                grab: pointer,
            });
        }
        // A new area, dragged open from here.
        let limit = |value: f32, side: u32| value.clamp(0.0, side as f32);
        let corner = Point::new(
            limit(pointer.x, canvas.width),
            limit(pointer.y, canvas.height),
        );
        Some(Drag::CropHandle {
            start: Area::between(corner, corner),
            handle: (1.0, 1.0),
        })
    }

    pub(super) fn crop_handle_at(&self, area: Area, pointer: Point) -> Option<(f32, f32)> {
        let reach = HANDLE_REACH * self.canvas_per_point();
        let near = |value: f32, min: f32, max: f32| {
            let (to_min, to_max) = ((value - min).abs(), (value - max).abs());
            if to_min.min(to_max) > reach {
                0.0
            } else if to_min < to_max {
                -1.0
            } else {
                1.0
            }
        };
        let is_close = (area.min.x - reach..=area.max.x + reach).contains(&pointer.x)
            && (area.min.y - reach..=area.max.y + reach).contains(&pointer.y);
        let handle = (
            near(pointer.x, area.min.x, area.max.x),
            near(pointer.y, area.min.y, area.max.y),
        );
        (is_close && handle != (0.0, 0.0)).then_some(handle)
    }

    fn text_layer_at(&self, point: Point) -> Option<LayerId> {
        self.layer_at(point).filter(|id| {
            let layer = self.document().layer(*id);
            layer.is_some_and(|layer| matches!(layer.content, document::LayerContent::Text(_)))
        })
    }

    pub(super) fn layer_at(&self, point: Point) -> Option<LayerId> {
        self.document()
            .layers()
            .iter()
            .rev()
            .filter(|layer| layer.visible)
            .find(|layer| {
                self.content_size(layer)
                    .is_some_and(|size| contains(layer.transform.to_canvas(size), size, point))
            })
            .map(|layer| layer.id())
    }

    /// The handles that a layer of this size on the screen has room for.
    pub(super) fn visible_handles(
        &self,
        transform: Transform,
        size: Size,
    ) -> impl Iterator<Item = Handle> {
        let unit = self.canvas_per_point();
        let width = size.width as f32 * transform.scale_x.abs() / unit;
        let height = size.height as f32 * transform.scale_y.abs() / unit;
        SCALE_HANDLES
            .into_iter()
            .filter(move |(x, y)| {
                (*x != 0.0 || width >= SHORT_SIDE) && (*y != 0.0 || height >= SHORT_SIDE)
            })
            .map(|(x, y)| Handle::Scale { x, y })
            .chain([Handle::Rotate])
    }

    pub(super) fn handle_at(
        &self,
        transform: Transform,
        size: Size,
        pointer: Point,
    ) -> Option<Handle> {
        let unit = self.canvas_per_point();
        let is_small = (size.width as f32 * transform.scale_x.abs())
            .min(size.height as f32 * transform.scale_y.abs())
            < SHORT_SIDE * unit;
        // Tiny layers are moved from anywhere inside and resized from just outside.
        if is_small && contains(transform.to_canvas(size), size, pointer) {
            return None;
        }
        self.visible_handles(transform, size).find(|handle| {
            handle_position(transform, size, *handle, ROTATE_DISTANCE * unit).distance(pointer)
                <= HANDLE_REACH * unit
        })
    }
}
