//! What is drawn over the canvas: outlines, handles, guides and the pointer.

use document::{Layer, LayerContent, Point};
use egui::{Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Ui, Vec2};

use super::{
    CloneSource, Editor,
    canvas::{Drag, ROTATE_DISTANCE},
    geometry::{Area, Handle, bounds, handle_position},
    selection::Selection,
    tool::Tool,
};

const GUIDE: Color32 = Color32::from_rgb(255, 80, 200);

impl Editor {
    pub(super) fn cursor(&self, pointer: Point, space: bool) -> CursorIcon {
        match &self.drag {
            Some(Drag::Pan | Drag::Move { .. } | Drag::MoveSelection { .. }) => {
                return CursorIcon::Grabbing;
            }
            Some(Drag::Handle { start, handle }) => {
                return handle_cursor(*handle, start.rotation, start.scale_x * start.scale_y < 0.0);
            }
            Some(Drag::CropHandle { handle, .. }) => return resize_cursor(*handle, 0.0),
            _ => {}
        }
        if space {
            return CursorIcon::Grab;
        }
        match self.tool {
            Tool::Hand => CursorIcon::Grab,
            Tool::Text => CursorIcon::Text,
            // The brush outline is the cursor.
            tool if tool.is_brush() => CursorIcon::None,
            Tool::Select => {
                let is_inside = |selection: &Selection| selection.contains(pointer);
                if self.selection.as_ref().is_some_and(is_inside) {
                    CursorIcon::Move
                } else {
                    CursorIcon::Crosshair
                }
            }
            Tool::Crop => {
                let Some(area) = self.crop else {
                    return CursorIcon::Crosshair;
                };
                match self.crop_handle_at(area, pointer) {
                    Some(handle) => resize_cursor(handle, 0.0),
                    None if area.contains(pointer)
                        && area != Area::whole(self.document().canvas()) =>
                    {
                        CursorIcon::Move
                    }
                    None => CursorIcon::Crosshair,
                }
            }
            Tool::Move => {
                let handle = self.selected_layer().and_then(|layer| {
                    let size = self.content_size(layer)?;
                    let handle = self.handle_at(layer.transform, size, pointer)?;
                    let transform = layer.transform;
                    let is_mirrored = transform.scale_x * transform.scale_y < 0.0;
                    Some(handle_cursor(handle, transform.rotation, is_mirrored))
                });
                match handle {
                    Some(cursor) => cursor,
                    None if self.layer_at(pointer).is_some() => CursorIcon::Move,
                    None => CursorIcon::Default,
                }
            }
            _ => CursorIcon::Crosshair,
        }
    }

    pub(super) fn paint_overlay(&self, ui: &Ui, response: &Response) {
        let painter = ui.painter_at(self.canvas_rect);
        self.paint_guides(&painter);
        if self.tool == Tool::Move {
            self.paint_handles(&painter);
        } else if self.tool.is_brush()
            && let Some(layer) = self.selected_layer()
        {
            self.paint_limits(&painter, layer);
        }
        if let Some(selection) = &self.selection {
            self.paint_selection(&painter, selection);
        }
        if let Some(area) = self.crop {
            self.paint_crop(&painter, area);
        }
        let pointer = response.hover_pos().or(response.interact_pointer_pos());
        if self.tool == Tool::Clone {
            self.paint_clone_source(&painter, pointer);
        }
        if let Some(position) = pointer.filter(|position| self.canvas_rect.contains(*position)) {
            if self.tool.is_brush() {
                self.paint_brush(ui, &painter, position);
            }
            if let Some(text) = self.drag_readout() {
                paint_readout(&painter, position + Vec2::new(18.0, 22.0), &text);
            }
        }
    }

    /// The numbers that change with the current drag.
    fn drag_readout(&self) -> Option<String> {
        let size = |area: Area| {
            let size = area.size();
            format!("{} × {}", size.width, size.height)
        };
        match self.drag.as_ref()? {
            Drag::Move { .. } => {
                let layer = self.selected_layer()?;
                let area = bounds(layer.transform, self.content_size(layer)?);
                Some(format!("{:.0}, {:.0}", area.min.x, area.min.y))
            }
            Drag::Handle { handle, .. } => {
                let transform = self.selected_layer()?.transform;
                if *handle == Handle::Rotate {
                    let degrees = document::normalized(transform.rotation).to_degrees();
                    return Some(format!("{degrees:.1}°"));
                }
                let content = self.content_size(self.selected_layer()?)?;
                Some(format!(
                    "{:.0} × {:.0}",
                    content.width as f32 * transform.scale_x.abs(),
                    content.height as f32 * transform.scale_y.abs()
                ))
            }
            Drag::Select { .. } | Drag::Freeform { .. } => self
                .selection
                .as_ref()
                .map(|selection| size(selection.area)),
            Drag::CropHandle { .. } => self.crop.map(size),
            Drag::Shape { .. } => match &self.selected_layer()?.content {
                LayerContent::Shape(shape) => {
                    Some(format!("{} × {}", shape.size.width, shape.size.height))
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn paint_guides(&self, painter: &egui::Painter) {
        let rect = self.canvas_rect;
        if let Some(x) = self.guides.0 {
            let x = self.to_screen(Point::new(x, 0.0)).x;
            painter.vline(x, rect.y_range(), (1.0, GUIDE));
        }
        if let Some(y) = self.guides.1 {
            let y = self.to_screen(Point::new(0.0, y)).y;
            painter.hline(rect.x_range(), y, (1.0, GUIDE));
        }
    }

    fn layer_corners(&self, layer: &Layer) -> Option<[Pos2; 4]> {
        let size = self.content_size(layer)?;
        let corners = layer.transform.to_canvas(size).corners(size);
        Some(corners.map(|corner| self.to_screen(corner)))
    }

    fn paint_handles(&self, painter: &egui::Painter) {
        let Some(layer) = self.selected_layer().filter(|layer| layer.visible) else {
            return;
        };
        let (Some(size), Some(corners)) = (self.content_size(layer), self.layer_corners(layer))
        else {
            return;
        };
        painter.add(egui::Shape::closed_line(
            corners.to_vec(),
            (1.5, style::accent()),
        ));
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
        painter.line_segment([edge, rotate], (1.5, style::accent()));
        for handle in self.visible_handles(layer.transform, size) {
            match handle {
                Handle::Rotate => {
                    painter.circle(rotate, 5.0, Color32::WHITE, (1.5, style::accent()));
                }
                Handle::Scale { .. } => paint_handle(painter, position(handle)),
            }
        }
    }

    /// Shows where painting on a layer ends, if that is somewhere on the canvas.
    fn paint_limits(&self, painter: &egui::Painter, layer: &Layer) {
        let Some(corners) = self.layer_corners(layer) else {
            return;
        };
        let canvas = self.screen_rect(Area::whole(self.document().canvas()));
        let is_everywhere = corners
            .iter()
            .all(|corner| !canvas.shrink(1.0).contains(*corner))
            && layer.transform.rotation == 0.0;
        if !is_everywhere {
            let line = [&corners[..], &corners[..1]].concat();
            let color = style::accent().gamma_multiply(0.7);
            painter.extend(egui::Shape::dashed_line(&line, (1.0, color), 6.0, 6.0));
        }
    }

    fn paint_brush(&self, ui: &Ui, painter: &egui::Painter, position: Pos2) {
        let radius = self.settings.brush_diameter / 2.0 / self.canvas_per_point();
        let is_straight = ui.input(|input| input.modifiers.shift) && self.drag.is_none();
        if let Some(start) = self.stroke_end.filter(|_| is_straight) {
            let line = [self.to_screen(start), position];
            painter.line_segment(line, (3.0, Color32::from_black_alpha(140)));
            painter.line_segment(line, (1.0, Color32::WHITE));
        }
        painter.circle_stroke(position, radius, (2.0, Color32::from_black_alpha(140)));
        painter.circle_stroke(position, radius, (1.0, Color32::WHITE));
        if radius < 3.0 {
            // Too small to find on its own.
            for (width, color) in [(3.0, Color32::from_black_alpha(140)), (1.0, Color32::WHITE)] {
                for direction in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                    let line = [position + direction * 6.0, position + direction * 11.0];
                    painter.line_segment(line, (width, color));
                }
            }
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
            for part in visible_parts(&line, self.canvas_rect) {
                // Black under white dashes is visible on any image.
                painter.add(egui::Shape::line(part.to_vec(), (1.0, Color32::BLACK)));
                painter.extend(egui::Shape::dashed_line(
                    part,
                    (1.0, Color32::WHITE),
                    5.0,
                    5.0,
                ));
            }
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
        let middle = rect.center();
        for handle in [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
            Pos2::new(middle.x, rect.top()),
            Pos2::new(middle.x, rect.bottom()),
            Pos2::new(rect.left(), middle.y),
            Pos2::new(rect.right(), middle.y),
        ] {
            paint_handle(painter, handle);
        }
    }
}

/// Leaves out what is outside of `view`, or a zoomed-in outline would need millions of dashes.
fn visible_parts(line: &[Pos2], view: Rect) -> impl Iterator<Item = &[Pos2]> {
    let is_visible = move |a: Pos2, b: Pos2| view.expand(1.0).intersects(Rect::from_two_pos(a, b));
    let mut start = 0;
    std::iter::from_fn(move || {
        while let Some([a, b]) = line.get(start..start + 2) {
            if is_visible(*a, *b) {
                let first = start;
                let hidden = line[start..]
                    .windows(2)
                    .position(|pair| !is_visible(pair[0], pair[1]));
                start = hidden.map_or(line.len(), |hidden| start + hidden);
                return Some(&line[first..(start + 1).min(line.len())]);
            }
            start += 1;
        }
        None
    })
}

fn paint_handle(painter: &egui::Painter, position: Pos2) {
    painter.rect(
        Rect::from_center_size(position, Vec2::splat(8.0)),
        1.5,
        Color32::WHITE,
        (1.5, style::accent()),
        egui::StrokeKind::Middle,
    );
}

fn paint_readout(painter: &egui::Painter, position: Pos2, text: &str) {
    let font = FontId::proportional(13.0);
    let text = painter.layout_no_wrap(text.into(), font, Color32::WHITE);
    let size = text.size() + Vec2::new(12.0, 6.0);
    // Stays readable at the edges of the canvas.
    let room = painter.clip_rect().max - size;
    let rect = Rect::from_min_size(position.min(room), size);
    painter.rect_filled(rect, 4.0, Color32::from_black_alpha(190));
    let place = Align2::CENTER_CENTER.align_size_within_rect(text.size(), rect);
    painter.galley(place.min, text, Color32::WHITE);
}

fn handle_cursor(handle: Handle, rotation: f32, is_mirrored: bool) -> CursorIcon {
    match handle {
        Handle::Rotate => CursorIcon::Alias,
        // The handles move along when a layer is mirrored.
        Handle::Scale { x, y } if is_mirrored => resize_cursor((-x, y), rotation),
        Handle::Scale { x, y } => resize_cursor((x, y), rotation),
    }
}

/// The arrows that come closest to the direction from the middle to the handle.
fn resize_cursor((x, y): (f32, f32), rotation: f32) -> CursorIcon {
    let angle = y.atan2(x) + rotation;
    let eighth = (angle / std::f32::consts::FRAC_PI_4).round() as i32;
    match eighth.rem_euclid(4) {
        0 => CursorIcon::ResizeHorizontal,
        1 => CursorIcon::ResizeNwSe,
        2 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeNeSw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_visible_parts_of_an_outline_are_drawn() {
        let view = Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0));
        let line = [
            (50.0, 50.0),
            (50.0, 300.0),
            (300.0, 300.0),
            (300.0, 50.0),
            (50.0, 50.0),
        ]
        .map(Pos2::from);
        let parts: Vec<&[Pos2]> = visible_parts(&line, view).collect();
        assert_eq!(parts, [&line[..2], &line[3..]]);
        assert_eq!(visible_parts(&line[1..4], view).count(), 0);
        assert_eq!(visible_parts(&line[..1], view).count(), 0);
    }
}
