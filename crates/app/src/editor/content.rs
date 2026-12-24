//! Creating and changing text and shapes.

use document::{
    Alignment, Layer, LayerContent, LayerId, Point, ShapeContent, ShapeKind, TextContent,
};
use egui::{Popup, PopupCloseBehavior, Ui};
use egui_phosphor::regular as icon;
use pixels::Size;

use super::{
    Editor,
    color::color_button,
    geometry::area_with_aspect,
    tool::Tool,
    widgets::{Change, SliderRow, icon_choice, row_label},
};
use crate::language::tr;

const MAX_SHAPE_SIDE: f32 = 32_768.0;

impl Editor {
    pub(super) fn add_text(&mut self, position: Point) {
        let content = TextContent {
            text: tr("Text").into(),
            font: self.settings.font.clone(),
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

    /// Dragging then changes its size as part of the same step to undo.
    pub(super) fn add_shape(&mut self, position: Point) -> LayerId {
        let settings = &self.settings;
        let is_line = matches!(settings.shape, ShapeKind::Line | ShapeKind::Arrow);
        let content = ShapeContent {
            kind: settings.shape,
            size: Size::new(1, 1),
            color: settings.color,
            stroke_width: (is_line || !settings.shape_filled).then_some(settings.shape_stroke),
            corner_radius: 0.0,
        };
        let name = shape_name(settings.shape);
        self.finish_edit();
        let id = self.edit_with_key(None, "shape", |document| {
            let id = document.add_layer(name, LayerContent::Shape(content));
            if let Some(layer) = document.layer_mut(id) {
                layer.transform.center = position;
            }
            id
        });
        self.selected = Some(id);
        self.paints_mask = false;
        id
    }

    /// For a click without dragging.
    pub(super) fn add_default_shape(&mut self, center: Point) {
        let canvas = self.document().canvas();
        let side = canvas.width.min(canvas.height) as f32 / 4.0;
        let (width, height) = match self.settings.shape {
            ShapeKind::Rectangle | ShapeKind::Ellipse => (side * 1.5, side),
            ShapeKind::Line | ShapeKind::Arrow => (side, 0.0),
        };
        let start = Point::new(center.x - width / 2.0, center.y - height / 2.0);
        let end = Point::new(center.x + width / 2.0, center.y + height / 2.0);
        let id = self.add_shape(start);
        self.drag_shape(id, start, end, false);
        self.set_tool(Tool::Move);
    }

    pub(super) fn drag_shape(&mut self, id: LayerId, anchor: Point, pointer: Point, regular: bool) {
        let kind = self.document().layer(id).map(|layer| &layer.content);
        let Some(LayerContent::Shape(ShapeContent { kind, .. })) = kind else {
            return;
        };
        let is_line = matches!(kind, ShapeKind::Line | ShapeKind::Arrow);
        let (pointer, aspect) = match (regular, is_line) {
            (true, true) => (at_regular_angle(anchor, pointer), None),
            (true, false) => (pointer, Some(1.0)),
            (false, _) => (pointer, None),
        };
        let area = area_with_aspect(anchor, pointer, aspect);
        let (dx, dy) = (pointer.x - anchor.x, pointer.y - anchor.y);
        self.edit_with_key(None, "shape", |document| {
            let Some(layer) = document.layer_mut(id) else {
                return;
            };
            let LayerContent::Shape(shape) = &mut layer.content else {
                return;
            };
            // Room for the thickness of flat lines and the head of arrows.
            let padding = match shape.kind {
                ShapeKind::Line => shape.stroke_width.unwrap_or(0.0),
                ShapeKind::Arrow => shape.stroke_width.unwrap_or(0.0) * 4.0,
                _ => 0.0,
            };
            let side = |length: f32| (length + padding).round().clamp(1.0, MAX_SHAPE_SIDE) as u32;
            shape.size = Size::new(side(area.width()), side(area.height()));
            layer.transform.center = area.center();
            // Lines run from the top left to the bottom right, so other directions are mirrored.
            layer.transform.scale_x = if is_line && dx < 0.0 { -1.0 } else { 1.0 };
            layer.transform.scale_y = if is_line && dy < 0.0 { -1.0 } else { 1.0 };
        });
    }

    pub(super) fn show_text(&mut self, ui: &mut Ui, layer: &Layer) {
        let LayerContent::Text(before) = &layer.content else {
            return;
        };
        let mut text = before.clone();
        let mut is_done = false;
        let mut output = egui::TextEdit::multiline(&mut text.text)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(tr("Type the text here"))
            .show(ui);
        let field = output.response.response;
        if std::mem::take(&mut self.focus_text) {
            field.request_focus();
            // Typing replaces the example text.
            let end = egui::text::CCursor::new(text.text.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
            output.state.cursor.set_char_range(Some(all));
            output.state.store(ui.ctx(), field.id);
        }
        is_done |= field.lost_focus();
        ui.horizontal(|ui| {
            self.show_font_button(ui, &mut text.font);
            let size = egui::DragValue::new(&mut text.size)
                .range(4.0..=2000.0)
                .clamp_existing_to_range(false)
                .max_decimals(0)
                .suffix(" px");
            let size = ui.add(size).on_hover_text(tr("Size of the letters"));
            is_done |= Change::of(&size).done;
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let recent = &mut self.settings.recent_colors;
            is_done |= color_button(ui, &mut text.color, recent, tr("Color of the text")).done;
            ui.add_space(4.0);
            if icon_choice(ui, icon::TEXT_B, tr("Bold"), text.bold) {
                text.bold = !text.bold;
            }
            if icon_choice(ui, icon::TEXT_ITALIC, tr("Italic"), text.italic) {
                text.italic = !text.italic;
            }
            for (alignment, icon, hint) in [
                (Alignment::Left, icon::TEXT_ALIGN_LEFT, tr("Align left")),
                (Alignment::Center, icon::TEXT_ALIGN_CENTER, tr("Center")),
                (Alignment::Right, icon::TEXT_ALIGN_RIGHT, tr("Align right")),
            ] {
                if icon_choice(ui, icon, hint, text.alignment == alignment) {
                    text.alignment = alignment;
                }
            }
        });
        if text != *before {
            self.settings.font.clone_from(&text.font);
            let content = LayerContent::Text(text);
            self.edit_continuously(layer.id(), "text", |layer| layer.content = content);
        }
        if is_done {
            self.finish_edit();
        }
    }

    fn show_font_button(&mut self, ui: &mut Ui, font: &mut String) {
        let label = format!("{font}  {}", icon::CARET_DOWN);
        let button = egui::Button::new(label)
            .truncate()
            .min_size([170.0, 22.0].into());
        let button = ui.add_sized([170.0, 22.0], button);
        let button = button.on_hover_text(tr("Font"));
        let popup = Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let was_opened = button.clicked();
        popup.show(|ui| {
            ui.set_width(230.0);
            let filter = egui::TextEdit::singleline(&mut self.font_filter)
                .hint_text(tr("Search fonts"))
                .desired_width(f32::INFINITY);
            let filter = ui.add(filter);
            if was_opened {
                self.font_filter.clear();
                filter.request_focus();
            }
            let wanted = self.font_filter.trim().to_lowercase();
            let found: Vec<&String> = self
                .fonts
                .iter()
                .filter(|name| name.to_lowercase().contains(&wanted))
                .collect();
            if found.is_empty() {
                ui.weak(tr("No font has this name"));
            }
            let row = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(260.0).show_rows(
                ui,
                row,
                found.len(),
                |ui, rows| {
                    for name in &found[rows] {
                        let entry = egui::Button::selectable(*name == font, name.as_str())
                            .truncate()
                            .min_size([ui.available_width(), row].into());
                        if ui.add(entry).clicked() {
                            font.clone_from(name);
                            ui.close();
                        }
                    }
                },
            );
        });
    }

    pub(super) fn show_shape(&mut self, ui: &mut Ui, layer: &Layer) {
        let LayerContent::Shape(before) = &layer.content else {
            return;
        };
        let mut shape = *before;
        let is_line = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow);
        let mut change = Change::default();
        ui.horizontal(|ui| {
            row_label(ui, tr("Color"));
            let recent = &mut self.settings.recent_colors;
            let hint = tr("Color of the shape");
            change = change.or(color_button(ui, &mut shape.color, recent, hint));
            if !is_line {
                let mut is_filled = shape.stroke_width.is_none();
                if style::toggle(ui, &mut is_filled, tr("Filled")).changed() {
                    shape.stroke_width = (!is_filled).then_some(self.settings.shape_stroke);
                }
            }
        });
        if let Some(width) = &mut shape.stroke_width {
            let hint = tr("How thick the line is, in pixels");
            let mut row = SliderRow::length(tr("Thickness"), hint, 500.0, 6.0);
            row.min = 1.0;
            row.logarithmic = Some(1.0);
            change = change.or(row.show(ui, width));
        }
        if shape.kind == ShapeKind::Rectangle {
            let most = shape.size.width.min(shape.size.height) as f32 / 2.0;
            let hint = tr("Rounds off the corners, in pixels");
            let mut row = SliderRow::length(tr("Corners"), hint, most.max(1.0), 0.0);
            row.logarithmic = None;
            row.decimals = 0;
            change = change.or(row.show(ui, &mut shape.corner_radius));
        }
        if shape != *before {
            let content = LayerContent::Shape(shape);
            self.edit_continuously(layer.id(), "shape style", |layer| layer.content = content);
        }
        if change.done {
            self.finish_edit();
        }
    }
}

/// Moves the end of a line so that it runs straight or in steps of 15 degrees.
fn at_regular_angle(start: Point, end: Point) -> Point {
    let step = std::f32::consts::PI / 12.0;
    let angle = (end.y - start.y).atan2(end.x - start.x);
    let (sin, cos) = ((angle / step).round() * step).sin_cos();
    let length = start.distance(end);
    Point::new(start.x + cos * length, start.y + sin * length)
}

pub fn shape_name(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Rectangle => tr("Rectangle"),
        ShapeKind::Ellipse => tr("Ellipse"),
        ShapeKind::Line => tr("Line"),
        ShapeKind::Arrow => tr("Arrow"),
    }
}
