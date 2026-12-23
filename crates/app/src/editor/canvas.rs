//! Pointer input on the canvas, and what is drawn over the image: outlines, handles, cursors.

use std::sync::Arc;

use document::{
    Alignment, CopySource, CopyStroke, LayerContent, LayerId, Point, RegionShape, Retouch,
    ShapeContent, ShapeKind, Stroke, StrokeMode, TextContent, Transform,
};
use egui::{Color32, CursorIcon, PointerButton, Pos2, Rect, Response, Sense, Ui};
use pixels::{Rgba8, Size};
use render::GpuImage;

use super::{
    CloneSource, Editor,
    geometry::{
        Area, Handle, SCALE_HANDLES, area_with_aspect, contains, drag_handle, handle_position, snap,
    },
    selection::Selection,
    tool::{ASPECTS, Selector, Tool},
    worker::WandRequest,
};
use crate::language::tr;
use crate::view::{Placement, View};

/// In logical points.
const HANDLE_REACH: f32 = 9.0;
/// Keeps the handles of a layer that fills the canvas reachable.
const FIT_MARGIN: f32 = 36.0;
const ROTATE_DISTANCE: f32 = 26.0;
const SNAP_DISTANCE: f32 = 6.0;
/// Closer points would only make strokes larger, not smoother.
const STROKE_STEP: f32 = 1.5;
const ACCENT: Color32 = Color32::from_rgb(64, 156, 255);

/// What the pointer is currently doing. Positions are on the canvas.
#[derive(Clone, Debug)]
pub enum Drag {
    Pan,
    Move { start: Transform, grab: Point },
    Handle { start: Transform, handle: Handle },
    Select { anchor: Point },
    Freeform { points: Vec<Point> },
    Stroke { points: Vec<Point> },
    Shape { anchor: Point, id: LayerId },
    CropCorner { anchor: Point },
    CropMove { start: Area, grab: Point },
}

/// A finished or growing brush movement, and where it belongs.
enum Mark {
    Mask(Arc<Stroke>),
    Retouch(Retouch),
}

impl Editor {
    /// The preview, and how to place it in the window.
    pub fn canvas_image(&self) -> Option<(&GpuImage, Placement, f32)> {
        let preview = self.preview.as_ref()?;
        let mut placement = self.view.placement();
        let (canvas, size) = (self.document().canvas(), preview.image.size());
        let (x, y) = (
            canvas.width as f32 / size.width as f32,
            canvas.height as f32 / size.height as f32,
        );
        placement.axis_x = placement.axis_x.map(|component| component * x);
        placement.axis_y = placement.axis_y.map(|component| component * y);
        placement.origin[0] += (self.canvas_rect.min.x * self.pixels_per_point).round();
        placement.origin[1] += (self.canvas_rect.min.y * self.pixels_per_point).round();
        Some((&preview.image, placement, self.view.scale()))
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
            self.view = View::new(canvas, viewport).with_margin(FIT_MARGIN * self.pixels_per_point);
            // Places on the old canvas mean nothing on the new one.
            self.selection = None;
            self.crop = self.crop.map(|_| Area::whole(canvas));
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

    fn to_canvas(&self, position: Pos2) -> Point {
        let [x, y] = self.in_view(position);
        let Placement { origin, .. } = self.view.placement();
        let scale = self.view.scale();
        Point::new((x - origin[0]) / scale, (y - origin[1]) / scale)
    }

    fn to_screen(&self, point: Point) -> Pos2 {
        let Placement { origin, .. } = self.view.placement();
        let scale = self.view.scale();
        let offset = egui::vec2(origin[0] + point.x * scale, origin[1] + point.y * scale);
        self.canvas_rect.min + offset / self.pixels_per_point
    }

    /// Canvas pixels per logical point.
    fn canvas_per_point(&self) -> f32 {
        self.pixels_per_point / self.view.scale()
    }

    fn handle_pointer(&mut self, ui: &Ui, response: &Response) {
        let Some(position) = response.interact_pointer_pos().or(response.hover_pos()) else {
            return;
        };
        let pointer = self.to_canvas(position);
        let (space, shift, control, alt) = ui.input(|input| {
            (
                input.key_down(egui::Key::Space),
                input.modifiers.shift,
                input.modifiers.command,
                input.modifiers.alt,
            )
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
            self.start_drag(self.to_canvas(origin));
        } else if response.clicked() && !space {
            if self.tool == Tool::Clone && (alt || self.clone_source.is_none()) {
                self.clone_source = Some(CloneSource::Place(pointer));
            } else {
                self.click(pointer);
            }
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
                self.continue_drag(pointer, shift, control);
            }
        }
        if response.drag_stopped() {
            self.end_drag();
        }
        ui.ctx().set_cursor_icon(self.cursor(pointer, space));
    }

    fn click(&mut self, pointer: Point) {
        match self.tool {
            Tool::Move => {
                let hit = self.layer_at(pointer);
                self.select_layer(hit);
            }
            Tool::Select => {
                self.selection = None;
                if self.settings.selector == Selector::Wand {
                    self.select_similar(pointer);
                }
            }
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => {
                self.start_drag(pointer);
                self.end_drag();
            }
            Tool::Text => self.add_text(pointer),
            Tool::Picker => self.pick_color(pointer),
            Tool::Crop | Tool::Shape | Tool::Hand => {}
        }
    }

    fn start_drag(&mut self, pointer: Point) {
        self.drag = match self.tool {
            Tool::Move => self.start_move(pointer),
            Tool::Select => match self.settings.selector {
                Selector::Rectangle | Selector::Ellipse => Some(Drag::Select { anchor: pointer }),
                Selector::Freeform => Some(Drag::Freeform {
                    points: vec![pointer],
                }),
                Selector::Wand => None,
            },
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => self.start_stroke(pointer),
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

    fn start_stroke(&mut self, pointer: Point) -> Option<Drag> {
        // Painting needs a layer; give the user one rather than nothing.
        if self.selected_layer().is_none() {
            self.add_paint_layer();
        }
        let id = self.selected?;
        let drag = Drag::Stroke {
            points: vec![pointer],
        };
        if let (Tool::Clone, Some(CloneSource::Place(place))) = (self.tool, self.clone_source) {
            let offset = Point::new(place.x - pointer.x, place.y - pointer.y);
            self.clone_source = Some(CloneSource::Offset(offset));
        }
        let mark = self.mark_on_layer(std::slice::from_ref(&pointer))?;
        self.finish_edit();
        self.edit_continuously(id, "stroke", |layer| match (mark, &mut layer.mask) {
            (Mark::Mask(stroke), Some(mask)) => mask.strokes.push(stroke),
            (Mark::Mask(_), None) => {}
            (Mark::Retouch(retouch), _) => layer.retouches.push(retouch),
        });
        Some(drag)
    }

    /// Converts canvas positions into a stroke in the selected layer's own pixels.
    fn mark_on_layer(&self, points: &[Point]) -> Option<Mark> {
        let layer = self.selected_layer()?;
        let inverse = layer
            .transform
            .to_canvas(self.content_size(layer)?)
            .inverse()?;
        let Rgba8([r, g, b, _]) = self.settings.color;
        let alpha = (self.settings.brush_opacity * 255.0).round() as u8;
        let stroke = Stroke {
            mode: if self.tool == Tool::Eraser {
                StrokeMode::Erase
            } else {
                StrokeMode::Paint
            },
            points: points.iter().map(|point| inverse.apply(*point)).collect(),
            diameter: self.settings.brush_diameter * inverse.mean_scale(),
            hardness: self.settings.brush_hardness,
            color: Rgba8([r, g, b, alpha]),
        };
        let source = match self.tool {
            Tool::Heal => CopySource::Matching,
            Tool::Clone => {
                let Some(CloneSource::Offset(offset)) = self.clone_source else {
                    return None;
                };
                // Only the direction and distance count, not the layer's position.
                let (from, to) = (inverse.apply(Point::default()), inverse.apply(offset));
                CopySource::Offset(Point::new(to.x - from.x, to.y - from.y))
            }
            _ if self.paints_mask && layer.mask.is_some() => {
                return Some(Mark::Mask(Arc::new(stroke)));
            }
            _ => return Some(Mark::Retouch(Retouch::Stroke(Arc::new(stroke)))),
        };
        let copy = CopyStroke { stroke, source };
        Some(Mark::Retouch(Retouch::Copy(Arc::new(copy))))
    }

    fn continue_drag(&mut self, pointer: Point, shift: bool, control: bool) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        match &mut drag {
            Drag::Pan => {}
            Drag::Move { start, grab } => self.drag_layer(*start, *grab, pointer, shift, control),
            Drag::Handle { start, handle } => {
                if let Some(layer) = self.selected_layer()
                    && let Some(size) = self.content_size(layer)
                {
                    let id = layer.id();
                    let transform = drag_handle(*start, size, *handle, pointer, !shift, shift);
                    self.edit_continuously(id, "transform", |layer| layer.transform = transform);
                }
            }
            Drag::Select { anchor } => {
                let area = area_with_aspect(*anchor, pointer, shift.then_some(1.0));
                let shape = match self.settings.selector {
                    Selector::Ellipse => RegionShape::Ellipse,
                    _ => RegionShape::Rectangle,
                };
                self.selection = Some(Selection { area, shape });
            }
            Drag::Freeform { points } => {
                points.push(pointer);
                self.selection = Selection::from_outlines(vec![points.clone()]);
            }
            Drag::Stroke { points } => {
                let step = STROKE_STEP * self.canvas_per_point();
                if points
                    .last()
                    .is_none_or(|last| last.distance(pointer) >= step)
                {
                    points.push(pointer);
                }
                self.extend_stroke(points);
            }
            Drag::Shape { anchor, id } => self.drag_shape(*id, *anchor, pointer, shift),
            Drag::CropCorner { anchor } => {
                let (_, aspect) = ASPECTS[self.settings.aspect];
                self.crop = Some(area_with_aspect(*anchor, pointer, aspect));
            }
            Drag::CropMove { start, grab } => {
                let canvas = self.document().canvas();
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
    fn drag_layer(
        &mut self,
        start: Transform,
        grab: Point,
        pointer: Point,
        straight: bool,
        free: bool,
    ) {
        let Some(layer) = self.selected_layer() else {
            return;
        };
        let (id, Some(size)) = (layer.id(), self.content_size(layer)) else {
            return;
        };
        let (mut dx, mut dy) = (pointer.x - grab.x, pointer.y - grab.y);
        if straight {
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
        if !free {
            let tolerance = SNAP_DISTANCE * self.canvas_per_point();
            let (center, x, y) = snap(transform, size, self.document().canvas(), tolerance);
            transform.center = center;
            self.guides = (x, y);
        }
        self.edit_continuously(id, "move", |layer| layer.transform = transform);
    }

    fn add_stroke_points(&mut self, positions: &[Pos2]) {
        let passed: Vec<Point> = positions.iter().map(|p| self.to_canvas(*p)).collect();
        let step = STROKE_STEP * self.canvas_per_point();
        if let Some(Drag::Stroke { points } | Drag::Freeform { points }) = &mut self.drag {
            for point in passed {
                if points
                    .last()
                    .is_none_or(|last| last.distance(point) >= step)
                {
                    points.push(point);
                }
            }
        }
    }

    fn extend_stroke(&mut self, points: &[Point]) {
        let (Some(id), Some(mark)) = (self.selected, self.mark_on_layer(points)) else {
            return;
        };
        self.edit_continuously(id, "stroke", |layer| match mark {
            Mark::Mask(stroke) => {
                let strokes = layer.mask.as_mut().map(|mask| &mut mask.strokes);
                if let Some(last) = strokes.and_then(|strokes| strokes.last_mut()) {
                    *last = stroke;
                }
            }
            Mark::Retouch(retouch) => {
                if let Some(last) = layer.retouches.last_mut() {
                    *last = retouch;
                }
            }
        });
    }

    fn select_similar(&self, start: Point) {
        if Area::whole(self.document().canvas()).contains(start) {
            self.worker.select(WandRequest {
                document: self.document().clone(),
                start,
                tolerance: self.settings.tolerance,
                everywhere: self.settings.wand_everywhere,
            });
        }
    }

    fn end_drag(&mut self) {
        match self.drag.take() {
            Some(Drag::Select { .. }) => {
                let canvas = self.document().canvas();
                self.selection = self.selection.take().and_then(|selection| {
                    Some(Selection {
                        area: selection.area.snapped(canvas)?,
                        ..selection
                    })
                });
            }
            Some(Drag::CropCorner { .. } | Drag::CropMove { .. }) => {
                let canvas = self.document().canvas();
                self.crop = self
                    .crop
                    .and_then(|area| area.snapped(canvas))
                    .or_else(|| Some(Area::whole(canvas)));
            }
            Some(Drag::Shape { .. }) => self.set_tool(Tool::Move),
            _ => {}
        }
        self.guides = (None, None);
        self.finish_edit();
    }

    fn start_crop(&self, pointer: Point) -> Option<Drag> {
        let area = self.crop?;
        let reach = HANDLE_REACH * self.canvas_per_point();
        let corners = area.corners();
        if let Some(index) = (0..4).find(|index| corners[*index].distance(pointer) <= reach) {
            return Some(Drag::CropCorner {
                anchor: corners[(index + 2) % 4],
            });
        }
        let is_whole = area == Area::whole(self.document().canvas());
        let is_inside = (area.min.x..area.max.x).contains(&pointer.x)
            && (area.min.y..area.max.y).contains(&pointer.y);
        Some(if is_inside && !is_whole {
            Drag::CropMove {
                start: area,
                grab: pointer,
            }
        } else {
            Drag::CropCorner { anchor: pointer }
        })
    }

    fn add_text(&mut self, position: Point) {
        let content = TextContent {
            text: tr("Text").into(),
            font: if cfg!(windows) {
                "Segoe UI"
            } else {
                "DejaVu Sans"
            }
            .into(),
            size: (self.document().canvas().height as f32 / 12.0)
                .clamp(12.0, 400.0)
                .round(),
            bold: false,
            italic: false,
            color: self.settings.color,
            alignment: Alignment::Left,
        };
        let id = self.edit(|document| {
            let id = document.add_layer(tr("Text"), LayerContent::Text(content));
            if let Some(layer) = document.layer_mut(id) {
                layer.transform.center = position;
            }
            id
        });
        self.select_layer(Some(id));
        self.set_tool(Tool::Move);
        self.focus_text = true;
    }

    fn add_shape(&mut self, position: Point) -> LayerId {
        let settings = &self.settings;
        let is_line = matches!(settings.shape, ShapeKind::Line | ShapeKind::Arrow);
        let content = ShapeContent {
            kind: settings.shape,
            size: Size::new(1, 1),
            color: settings.color,
            stroke_width: (is_line || !settings.shape_filled).then_some(settings.shape_stroke),
        };
        let name = shape_name(settings.shape);
        self.finish_edit();
        let id = self.edit(|document| {
            let id = document.add_layer(name, LayerContent::Shape(content));
            if let Some(layer) = document.layer_mut(id) {
                layer.transform.center = position;
            }
            id
        });
        self.select_layer(Some(id));
        id
    }

    fn drag_shape(&mut self, id: LayerId, anchor: Point, pointer: Point, regular: bool) {
        let area = area_with_aspect(anchor, pointer, regular.then_some(1.0));
        let (dx, dy) = (pointer.x - anchor.x, pointer.y - anchor.y);
        self.edit_continuously(id, "shape", |layer| {
            let LayerContent::Shape(shape) = &mut layer.content else {
                return;
            };
            let is_line = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow);
            // Room for the thickness of flat lines and the head of arrows.
            let padding = match shape.kind {
                ShapeKind::Line => shape.stroke_width.unwrap_or(0.0),
                ShapeKind::Arrow => shape.stroke_width.unwrap_or(0.0) * 4.0,
                _ => 0.0,
            };
            let side = |length: f32| ((length + padding).round() as u32).clamp(1, 32_768);
            shape.size = Size::new(side(area.width()), side(area.height()));
            layer.transform.center = area.center();
            // Lines run from the top left to the bottom right, so other directions are mirrored.
            layer.transform.scale_x = if is_line && dx < 0.0 { -1.0 } else { 1.0 };
            layer.transform.scale_y = if is_line && dy < 0.0 { -1.0 } else { 1.0 };
        });
    }

    fn layer_at(&self, point: Point) -> Option<LayerId> {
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

    fn handle_at(&self, transform: Transform, size: Size, pointer: Point) -> Option<Handle> {
        let unit = self.canvas_per_point();
        SCALE_HANDLES
            .into_iter()
            .map(|(x, y)| Handle::Scale { x, y })
            .chain([Handle::Rotate])
            .find(|handle| {
                handle_position(transform, size, *handle, ROTATE_DISTANCE * unit).distance(pointer)
                    <= HANDLE_REACH * unit
            })
    }

    fn cursor(&self, pointer: Point, space: bool) -> CursorIcon {
        if matches!(self.drag, Some(Drag::Pan)) {
            return CursorIcon::Grabbing;
        }
        if space {
            return CursorIcon::Grab;
        }
        match self.tool {
            Tool::Hand => CursorIcon::Grab,
            Tool::Text => CursorIcon::Text,
            // The brush outline is the cursor.
            tool if tool.is_brush() => CursorIcon::None,
            _ if self.tool != Tool::Move => CursorIcon::Crosshair,
            _ => {
                let handle = self.selected_layer().and_then(|layer| {
                    let size = self.content_size(layer)?;
                    self.handle_at(layer.transform, size, pointer)
                });
                match handle {
                    Some(Handle::Rotate) => CursorIcon::Alias,
                    Some(Handle::Scale { .. }) => CursorIcon::PointingHand,
                    None if self.layer_at(pointer).is_some() => CursorIcon::Move,
                    None => CursorIcon::Default,
                }
            }
        }
    }

    fn paint_overlay(&self, ui: &Ui, response: &Response) {
        let painter = ui.painter_at(self.canvas_rect);
        let canvas = self.document().canvas();
        for (line, is_vertical) in [(self.guides.0, true), (self.guides.1, false)] {
            let Some(line) = line else { continue };
            let (from, to) = if is_vertical {
                (
                    Point::new(line, 0.0),
                    Point::new(line, canvas.height as f32),
                )
            } else {
                (Point::new(0.0, line), Point::new(canvas.width as f32, line))
            };
            painter.line_segment(
                [self.to_screen(from), self.to_screen(to)],
                (1.0, Color32::from_rgb(255, 80, 200)),
            );
        }
        if self.tool == Tool::Move {
            self.paint_handles(&painter);
        }
        if let Some(selection) = &self.selection {
            self.paint_selection(&painter, selection);
        }
        if let Some(area) = self.crop {
            self.paint_crop(&painter, area);
        }
        if self.tool == Tool::Clone {
            self.paint_clone_source(&painter, response.hover_pos());
        }
        if self.tool.is_brush()
            && let Some(position) = response.hover_pos()
        {
            let radius = self.settings.brush_diameter / 2.0 / self.canvas_per_point();
            painter.circle_stroke(position, radius, (2.0, Color32::from_black_alpha(140)));
            painter.circle_stroke(position, radius, (1.0, Color32::WHITE));
        }
    }

    fn paint_handles(&self, painter: &egui::Painter) {
        let Some(layer) = self.selected_layer().filter(|layer| layer.visible) else {
            return;
        };
        let Some(size) = self.content_size(layer) else {
            return;
        };
        let corners = layer
            .transform
            .to_canvas(size)
            .corners(size)
            .map(|corner| self.to_screen(corner));
        painter.add(egui::Shape::closed_line(corners.to_vec(), (1.5, ACCENT)));
        let position = |handle| {
            let distance = ROTATE_DISTANCE * self.canvas_per_point();
            self.to_screen(handle_position(layer.transform, size, handle, distance))
        };
        let above = if layer.transform.scale_y < 0.0 {
            1.0
        } else {
            -1.0
        };
        let edge = position(Handle::Scale { x: 0.0, y: above });
        let rotate = position(Handle::Rotate);
        painter.line_segment([edge, rotate], (1.5, ACCENT));
        painter.circle(rotate, 5.0, Color32::WHITE, (1.5, ACCENT));
        for (x, y) in SCALE_HANDLES {
            let square =
                Rect::from_center_size(position(Handle::Scale { x, y }), egui::Vec2::splat(8.0));
            painter.rect(
                square,
                1.5,
                Color32::WHITE,
                (1.5, ACCENT),
                egui::StrokeKind::Middle,
            );
        }
    }

    fn screen_rect(&self, area: Area) -> Rect {
        Rect::from_min_max(self.to_screen(area.min), self.to_screen(area.max))
    }

    fn paint_selection(&self, painter: &egui::Painter, selection: &Selection) {
        for outline in selection.outlines() {
            let mut line: Vec<Pos2> = outline.iter().map(|p| self.to_screen(*p)).collect();
            // Details smaller than a screen pixel would only cost time.
            line.dedup_by(|a, b| a.distance(*b) < 1.0);
            line.extend(line.first().copied());
            // Black under white dashes is visible on any image.
            painter.add(egui::Shape::line(line.clone(), (1.0, Color32::BLACK)));
            painter.extend(egui::Shape::dashed_line(
                &line,
                (1.0, Color32::WHITE),
                5.0,
                5.0,
            ));
        }
    }

    fn paint_clone_source(&self, painter: &egui::Painter, pointer: Option<Pos2>) {
        let place = match (self.clone_source, pointer) {
            (Some(CloneSource::Place(place)), _) => self.to_screen(place),
            (Some(CloneSource::Offset(offset)), Some(pointer)) => {
                pointer + egui::vec2(offset.x, offset.y) / self.canvas_per_point()
            }
            _ => return,
        };
        for (width, color) in [(3.0, Color32::BLACK), (1.0, Color32::WHITE)] {
            painter.hline(place.x - 7.0..=place.x + 7.0, place.y, (width, color));
            painter.vline(place.x, place.y - 7.0..=place.y + 7.0, (width, color));
        }
    }

    fn paint_crop(&self, painter: &egui::Painter, area: Area) {
        let rect = self.screen_rect(area);
        let all = self.canvas_rect;
        let shade = Color32::from_black_alpha(150);
        for outside in [
            Rect::from_min_max(all.min, Pos2::new(all.max.x, rect.min.y)),
            Rect::from_min_max(Pos2::new(all.min.x, rect.max.y), all.max),
            Rect::from_min_max(
                Pos2::new(all.min.x, rect.min.y),
                Pos2::new(rect.min.x, rect.max.y),
            ),
            Rect::from_min_max(
                Pos2::new(rect.max.x, rect.min.y),
                Pos2::new(all.max.x, rect.max.y),
            ),
        ] {
            painter.rect_filled(outside, 0.0, shade);
        }
        let thirds = Color32::from_white_alpha(70);
        for part in [1.0 / 3.0, 2.0 / 3.0] {
            let x = egui::lerp(rect.x_range(), part);
            let y = egui::lerp(rect.y_range(), part);
            painter.vline(x, rect.y_range(), (1.0, thirds));
            painter.hline(rect.x_range(), y, (1.0, thirds));
        }
        painter.rect_stroke(rect, 0.0, (1.5, Color32::WHITE), egui::StrokeKind::Middle);
        for corner in [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ] {
            painter.circle(corner, 6.0, Color32::WHITE, (1.5, ACCENT));
        }
    }
}

pub fn shape_name(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Rectangle => tr("Rectangle"),
        ShapeKind::Ellipse => tr("Ellipse"),
        ShapeKind::Line => tr("Line"),
        ShapeKind::Arrow => tr("Arrow"),
    }
}
