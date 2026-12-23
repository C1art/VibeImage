//! The editor's bars and the side panel.

use crate::language::{key, tr};
use document::{
    Adjustments, Alignment, BlendMode, Filters, Layer, LayerContent, LayerId, ShapeKind,
};
use egui::{Align, Align2, Color32, Layout, Rect, RichText, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pixels::Rgba8;

use super::{
    Close, Editor, EditorAction,
    canvas::shape_name,
    geometry::area_with_aspect,
    tool::{ASPECTS, Selector, Tool},
};

const ROW_HEIGHT: f32 = 34.0;

impl Editor {
    pub fn show(&mut self, ui: &mut Ui, notice: Option<&str>) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        egui::Panel::top("editor bar")
            .exact_size(44.0)
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.show_top_bar(ui, &mut actions);
                });
            });
        egui::Panel::top("tool options")
            .exact_size(40.0)
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    self.show_tool_options(ui);
                });
            });
        egui::Panel::left("tools")
            .exact_size(48.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                for tool in Tool::ALL {
                    let hint = format!("{} ({})", tool.name(), tool.key().name());
                    if icon_button(ui, tool.icon(), &hint, self.tool == tool) {
                        self.set_tool(tool);
                    }
                }
            });
        egui::Panel::right("layers")
            .exact_size(280.0)
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(6.0);
                    self.show_layers(ui, &mut actions);
                    if let Some(layer) = self.selected_layer().cloned() {
                        ui.separator();
                        self.show_properties(ui, &layer);
                    }
                });
            });
        self.show_canvas(ui);
        if let Some(notice) = notice {
            egui::Area::new(egui::Id::unique("editor notice"))
                .fixed_pos(self.canvas_rect.center_bottom() - Vec2::new(0.0, 24.0))
                .pivot(Align2::CENTER_BOTTOM)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(notice));
                });
        }
        self.show_dialog(ui.ctx(), &mut actions);
        actions
    }

    fn show_top_bar(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        if icon_button(ui, icon::ARROW_LEFT, tr("Back to viewing"), false) {
            actions.extend(self.request_close(Close::Editor));
        }
        ui.separator();
        let (can_undo, can_redo) = (self.history.can_undo(), self.history.can_redo());
        ui.add_enabled_ui(can_undo, |ui| {
            if icon_button(ui, icon::ARROW_U_UP_LEFT, tr("Undo (Ctrl+Z)"), false) {
                self.undo();
            }
        });
        ui.add_enabled_ui(can_redo, |ui| {
            if icon_button(ui, icon::ARROW_U_UP_RIGHT, tr("Redo (Ctrl+Y)"), false) {
                self.redo();
            }
        });
        ui.separator();
        ui.menu_button(tr("Image"), |ui| {
            ui.set_min_width(190.0);
            if ui.button(tr("Resize image…")).clicked() {
                self.open_resize_image();
                ui.close();
            }
            if ui.button(tr("Resize canvas…")).clicked() {
                self.open_resize_canvas();
                ui.close();
            }
            let crop = egui::Button::new(tr("Crop to selection"));
            if ui.add_enabled(self.selection.is_some(), crop).clicked() {
                self.crop_to_selection();
                ui.close();
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let export =
                egui::Button::new(format!("{} {}", icon::EXPORT, tr("Export"))).selected(true);
            if ui
                .add(export)
                .on_hover_text(tr("Save as an image (Ctrl+E)"))
                .clicked()
            {
                self.open_export();
            }
            let save = format!("{} {}", icon::FLOPPY_DISK, tr("Save project"));
            let hint = tr("Keep all layers in a project file (Ctrl+S)");
            if ui.button(save).on_hover_text(hint).clicked() {
                actions.push(EditorAction::SaveProject {
                    choose_path: false,
                    close: None,
                });
            }
            ui.separator();
            let zoom = format!("{:.0}%", self.view.scale() * 100.0);
            let zoom = egui::Button::new(zoom)
                .frame(false)
                .min_size([48.0, 30.0].into());
            if ui
                .add(zoom)
                .on_hover_text(tr("Switch between fit (0) and 100% (1)"))
                .clicked()
            {
                self.view.toggle_actual_size(self.view.center());
            }
            let size = self.document().canvas();
            ui.weak(format!("{} × {}", size.width, size.height));
            ui.separator();
            let mark = if self.has_unsaved_changes() { "*" } else { "" };
            let title = format!("{}{mark}", self.name);
            ui.add(egui::Label::new(title).truncate().selectable(false));
        });
    }

    fn show_tool_options(&mut self, ui: &mut Ui) {
        let settings = &mut self.settings;
        match self.tool {
            Tool::Move => {
                ui.weak(tr(
                    "Drag to move. Shift: straight or free proportions. Ctrl: no snapping.",
                ));
            }
            Tool::Select => {
                for (selector, icon, hint) in [
                    (Selector::Rectangle, icon::RECTANGLE_DASHED, tr("Rectangle")),
                    (Selector::Ellipse, icon::CIRCLE_DASHED, tr("Ellipse")),
                    (Selector::Freeform, icon::LASSO, tr("Freeform")),
                    (Selector::Wand, icon::MAGIC_WAND, tr("Similar colors")),
                ] {
                    if icon_button(ui, icon, hint, settings.selector == selector) {
                        settings.selector = selector;
                    }
                }
                if settings.selector == Selector::Wand {
                    percent_slider(ui, &mut settings.tolerance, 0.0, tr("Tolerance"));
                    ui.checkbox(&mut settings.wand_everywhere, tr("Everywhere"));
                }
                if self.selection.is_some() {
                    ui.separator();
                    if ui.button(tr("Clear area")).on_hover_text("Del").clicked() {
                        self.delete();
                    }
                    if ui.button(tr("Crop to selection")).clicked() {
                        self.crop_to_selection();
                    }
                    if ui
                        .button(tr("Invert"))
                        .on_hover_text("Ctrl+Shift+I")
                        .clicked()
                    {
                        self.invert_selection();
                    }
                    if ui.button(tr("Deselect")).on_hover_text("Ctrl+D").clicked() {
                        self.selection = None;
                    }
                }
            }
            Tool::Crop => self.show_crop_options(ui),
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => {
                if self.tool == Tool::Brush && !self.paints_mask {
                    color_button(ui, &mut settings.color);
                }
                ui.add(
                    egui::Slider::new(&mut settings.brush_diameter, 1.0..=1000.0)
                        .logarithmic(true)
                        .fixed_decimals(0)
                        .text(tr("Size")),
                )
                .on_hover_text("[ and ]");
                percent_slider(ui, &mut settings.brush_hardness, 0.0, tr("Hardness"));
                percent_slider(ui, &mut settings.brush_opacity, 0.01, tr("Opacity"));
                if self.tool == Tool::Clone {
                    ui.separator();
                    ui.weak(if self.clone_source.is_none() {
                        tr("Click the place to copy from")
                    } else {
                        tr("Alt+click to copy from another place")
                    });
                } else if self.tool != Tool::Heal && self.paints_mask {
                    ui.separator();
                    ui.weak(if self.tool == Tool::Brush {
                        tr("Mask: painting shows the layer again")
                    } else {
                        tr("Mask: erasing hides the layer")
                    });
                }
            }
            Tool::Text => {
                color_button(ui, &mut settings.color);
                ui.weak(tr("Click where the text should go."));
            }
            Tool::Shape => {
                color_button(ui, &mut settings.color);
                for (kind, icon) in [
                    (ShapeKind::Rectangle, icon::RECTANGLE),
                    (ShapeKind::Ellipse, icon::CIRCLE),
                    (ShapeKind::Line, icon::LINE_SEGMENT),
                    (ShapeKind::Arrow, icon::ARROW_UP_RIGHT),
                ] {
                    if icon_button(ui, icon, shape_name(kind), settings.shape == kind) {
                        settings.shape = kind;
                    }
                }
                let is_line = matches!(settings.shape, ShapeKind::Line | ShapeKind::Arrow);
                if !is_line {
                    ui.checkbox(&mut settings.shape_filled, tr("Filled"));
                }
                if is_line || !settings.shape_filled {
                    ui.add(
                        egui::Slider::new(&mut settings.shape_stroke, 1.0..=100.0)
                            .logarithmic(true)
                            .fixed_decimals(0)
                            .text(tr("Thickness")),
                    );
                }
            }
            Tool::Picker => {
                color_button(ui, &mut settings.color);
                ui.weak(tr("Click on the image to pick its color."));
            }
            Tool::Hand => {
                ui.weak(tr(
                    "Drag to move the view. Holding Space does the same with any tool.",
                ));
            }
        }
    }

    fn show_crop_options(&mut self, ui: &mut Ui) {
        let before = self.settings.aspect;
        egui::ComboBox::from_id_salt("aspect")
            .selected_text(tr(ASPECTS[before].0))
            .width(70.0)
            .show_ui(ui, |ui| {
                for (index, (name, _)) in ASPECTS.iter().enumerate() {
                    ui.selectable_value(&mut self.settings.aspect, index, tr(name));
                }
            });
        if self.settings.aspect != before
            && let (Some(area), (_, Some(aspect))) = (self.crop, ASPECTS[self.settings.aspect])
        {
            // The largest area with the new proportions within the old one.
            let width = area.width().min(area.height() * aspect);
            let center = area.center();
            let half = document::Point::new(width / 2.0, width / aspect / 2.0);
            self.crop = Some(area_with_aspect(
                document::Point::new(center.x - half.x, center.y - half.y),
                document::Point::new(center.x + half.x, center.y + half.y),
                None,
            ));
        }
        let mut straighten = self.straighten;
        ui.add(
            egui::Slider::new(&mut straighten, -45.0..=45.0)
                .suffix("°")
                .fixed_decimals(1)
                .text(tr("Straighten")),
        );
        self.set_straighten(straighten);
        if let Some(size) = self.crop.map(|area| area.size()) {
            ui.weak(format!("{} × {}", size.width, size.height));
        }
        let apply = egui::Button::new(tr("Apply")).selected(true);
        if ui.add(apply).on_hover_text("Enter").clicked() {
            self.apply_crop();
        }
        if ui.button(tr("Cancel")).on_hover_text("Esc").clicked() {
            self.set_tool(Tool::Move);
        }
    }

    fn show_layers(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, icon::IMAGE, tr("Add an image (Ctrl+O)"), false) {
                actions.push(EditorAction::AddImages);
            }
            if icon_button(ui, icon::PLUS, tr("New empty layer (Ctrl+Shift+N)"), false) {
                self.add_paint_layer();
            }
            ui.add_enabled_ui(self.selected.is_some(), |ui| {
                if icon_button(ui, icon::COPY, tr("Duplicate (Ctrl+J)"), false) {
                    self.duplicate();
                }
                if icon_button(ui, icon::CARET_UP, tr("Move up (Ctrl+])"), false) {
                    self.move_selected(1);
                }
                if icon_button(ui, icon::CARET_DOWN, tr("Move down (Ctrl+[)"), false) {
                    self.move_selected(-1);
                }
                let has_below = self
                    .selected
                    .and_then(|id| self.document().index_of(id))
                    .is_some_and(|index| index > 0);
                ui.add_enabled_ui(has_below, |ui| {
                    if icon_button(ui, icon::ARROWS_MERGE, tr("Merge down"), false) {
                        actions.extend(self.merge_down());
                    }
                });
                if icon_button(ui, icon::TRASH, tr("Delete layer"), false) {
                    self.delete_layer();
                }
            });
        });
        ui.add_space(4.0);

        let layers = self.document().layers().to_vec();
        if layers.is_empty() {
            ui.weak(tr("No layers yet. Add an image or start painting."));
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        let top = ui.cursor().min.y;
        let mut drop = None;
        for layer in layers.iter().rev() {
            if let Some(pointer) = self.show_layer_row(ui, layer) {
                drop = Some((layer.id(), pointer));
            }
        }
        if let Some((id, pointer)) = drop {
            let last = layers.len() - 1;
            let row = ((pointer.y - top) / (ROW_HEIGHT + 2.0)).clamp(0.0, last as f32) as usize;
            // The list shows the topmost layer first.
            let target = last - row;
            if ui.input(|input| input.pointer.any_released()) {
                if self.document().index_of(id) != Some(target) {
                    self.edit(|document| document.move_layer(id, target));
                }
            } else {
                let y = top + row as f32 * (ROW_HEIGHT + 2.0);
                let place = Rect::from_min_size(
                    egui::pos2(ui.min_rect().left(), y),
                    Vec2::new(ui.available_width(), ROW_HEIGHT),
                );
                let color = ui.visuals().selection.stroke.color;
                ui.painter()
                    .rect_stroke(place, 4.0, (1.5, color), egui::StrokeKind::Inside);
            }
        }
    }

    /// Returns the pointer position while the row is being dragged, and when it is dropped.
    fn show_layer_row(&mut self, ui: &mut Ui, layer: &Layer) -> Option<egui::Pos2> {
        let id = layer.id();
        let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let is_selected = self.selected == Some(id);
        let visuals = ui.style().interact_selectable(&response, is_selected);
        if is_selected || response.hovered() {
            ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
        }
        if response.clicked() {
            self.select_layer(Some(id));
        }
        if response.double_clicked() {
            self.renaming = Some((id, layer.name.clone()));
        }
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id)
                .max_rect(rect.shrink2(Vec2::new(4.0, 2.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let eye = if layer.visible {
            icon::EYE
        } else {
            icon::EYE_SLASH
        };
        let eye = egui::Button::new(RichText::new(eye).size(16.0)).frame(false);
        if row.add(eye).on_hover_text(tr("Show or hide")).clicked() {
            self.edit(|document| {
                if let Some(layer) = document.layer_mut(id) {
                    layer.visible = !layer.visible;
                }
            });
        }
        row.label(match layer.content {
            LayerContent::Image(_) => icon::IMAGE,
            LayerContent::Paint(_) => icon::PAINT_BRUSH,
            LayerContent::Text(_) => icon::TEXT_T,
            LayerContent::Shape(_) => icon::SHAPES,
        });
        if layer.mask.is_some() {
            row.label(RichText::new(icon::MASK_HAPPY).weak());
        }
        if let Some((_, name)) = self.renaming.as_mut().filter(|(renamed, _)| *renamed == id) {
            let field = row.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
            if field.lost_focus() {
                let name = name.trim().to_owned();
                self.renaming = None;
                if !name.is_empty() && !ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.edit(|document| {
                        if let Some(layer) = document.layer_mut(id) {
                            layer.name = name;
                        }
                    });
                }
            } else if !field.has_focus() {
                field.request_focus();
            }
        } else {
            let name = RichText::new(&layer.name).color(if layer.visible {
                visuals.text_color()
            } else {
                Color32::GRAY
            });
            row.add(egui::Label::new(name).truncate().selectable(false));
        }
        (response.dragged() || response.drag_stopped())
            .then(|| response.interact_pointer_pos())
            .flatten()
    }

    fn show_properties(&mut self, ui: &mut Ui, layer: &Layer) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.spacing_mut().slider_width = 130.0;
        let id = layer.id();
        self.slider(
            ui,
            id,
            "opacity",
            layer.opacity,
            0.0,
            tr("Opacity"),
            |l, value| {
                l.opacity = value;
            },
        );
        let mut blend = layer.blend;
        egui::ComboBox::from_label(tr("Blending"))
            .selected_text(blend_name(blend))
            .show_ui(ui, |ui| {
                for mode in BlendMode::ALL {
                    ui.selectable_value(&mut blend, mode, blend_name(mode));
                }
            });
        if blend != layer.blend {
            self.edit_layer(id, |layer| layer.blend = blend);
        }

        match &layer.content {
            LayerContent::Text(_) => self.show_text(ui, layer),
            LayerContent::Shape(_) => self.show_shape(ui, layer),
            _ => {}
        }
        self.show_transform(ui, layer);
        let is_drawn = !matches!(layer.content, LayerContent::Image(_));
        egui::CollapsingHeader::new(tr("Adjustments"))
            .default_open(!is_drawn)
            .show(ui, |ui| self.show_adjustments(ui, layer));
        egui::CollapsingHeader::new(tr("Levels and curves"))
            .show(ui, |ui| self.show_tones(ui, layer));
        egui::CollapsingHeader::new(tr("Effects")).show(ui, |ui| self.show_filters(ui, layer));
        egui::CollapsingHeader::new(tr("Mask"))
            .default_open(layer.mask.is_some())
            .show(ui, |ui| self.show_mask(ui, layer));
    }

    fn show_transform(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut transform = layer.transform;
        let mut is_done = false;
        egui::Grid::new("transform").num_columns(4).show(ui, |ui| {
            let mut field = |ui: &mut Ui, label: &str, drag: egui::DragValue<'_>| {
                ui.label(label);
                let response = ui.add(drag);
                is_done |= response.drag_stopped() || response.lost_focus();
                response.changed()
            };
            let x = egui::DragValue::new(&mut transform.center.x).fixed_decimals(0);
            field(ui, "X", x);
            let y = egui::DragValue::new(&mut transform.center.y).fixed_decimals(0);
            field(ui, "Y", y);
            ui.end_row();
            let mut scale = transform.scale_x.abs() * 100.0;
            let drag = egui::DragValue::new(&mut scale)
                .range(0.1..=10_000.0)
                .suffix("%")
                .max_decimals(1);
            if field(ui, tr("Scale"), drag) {
                let factor = scale / 100.0 / transform.scale_x.abs();
                transform.scale_x *= factor;
                transform.scale_y *= factor;
            }
            let mut degrees = transform.rotation.to_degrees();
            let drag = egui::DragValue::new(&mut degrees)
                .suffix("°")
                .max_decimals(1);
            if field(ui, tr("Angle"), drag) {
                transform.rotation = degrees.to_radians();
            }
            ui.end_row();
        });
        ui.horizontal(|ui| {
            if icon_button(ui, icon::ARROW_COUNTER_CLOCKWISE, tr("Rotate left"), false) {
                transform.rotation -= std::f32::consts::FRAC_PI_2;
                is_done = true;
            }
            if icon_button(ui, icon::ARROW_CLOCKWISE, tr("Rotate right"), false) {
                transform.rotation += std::f32::consts::FRAC_PI_2;
                is_done = true;
            }
            if icon_button(ui, icon::FLIP_HORIZONTAL, tr("Flip horizontally"), false) {
                transform.scale_x = -transform.scale_x;
                transform.rotation = -transform.rotation;
                is_done = true;
            }
            if icon_button(ui, icon::FLIP_VERTICAL, tr("Flip vertically"), false) {
                transform.scale_y = -transform.scale_y;
                transform.rotation = -transform.rotation;
                is_done = true;
            }
            if ui.button(tr("Reset")).clicked() {
                transform = document::Transform::at(self.document().canvas_center());
                is_done = true;
            }
        });
        if transform != layer.transform {
            self.edit_continuously(id, "transform", |layer| layer.transform = transform);
        }
        if is_done {
            self.finish_edit();
        }
    }

    fn show_adjustments(&mut self, ui: &mut Ui, layer: &Layer) {
        type Field = fn(&mut Adjustments) -> &mut f32;
        const FIELDS: [(&str, Field); 8] = [
            (key("Brightness"), |a| &mut a.brightness),
            (key("Contrast"), |a| &mut a.contrast),
            (key("Exposure"), |a| &mut a.exposure),
            (key("Highlights"), |a| &mut a.highlights),
            (key("Shadows"), |a| &mut a.shadows),
            (key("Saturation"), |a| &mut a.saturation),
            (key("Warmth"), |a| &mut a.temperature),
            (key("Tint"), |a| &mut a.tint),
        ];
        let mut adjustments = layer.adjustments;
        for (label, field) in FIELDS {
            let value = *field(&mut adjustments);
            self.slider(
                ui,
                layer.id(),
                label,
                value,
                -1.0,
                tr(label),
                |layer, value| {
                    *field(&mut layer.adjustments) = value;
                },
            );
        }
        let reset = egui::Button::new(tr("Reset"));
        if ui.add_enabled(!adjustments.is_neutral(), reset).clicked() {
            self.edit_layer(layer.id(), |l| l.adjustments = Adjustments::default());
        }
    }

    fn show_filters(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut filters = layer.filters;
        let blur = ui.add(
            egui::Slider::new(&mut filters.blur, 0.0..=100.0)
                .logarithmic(true)
                .smallest_positive(0.5)
                .max_decimals(1)
                .text(tr("Blur")),
        );
        self.apply_slider(&blur, id, "blur", |l| l.filters.blur = filters.blur);
        self.slider(
            ui,
            id,
            "sharpen",
            filters.sharpen,
            0.0,
            tr("Sharpen"),
            |l, value| {
                l.filters.sharpen = value;
            },
        );
        ui.checkbox(&mut filters.grayscale, tr("Black and white"));
        ui.checkbox(&mut filters.invert, tr("Invert colors"));
        if (filters.grayscale, filters.invert) != (layer.filters.grayscale, layer.filters.invert) {
            self.edit_layer(id, |l| {
                l.filters.grayscale = filters.grayscale;
                l.filters.invert = filters.invert;
            });
        }
        let reset = egui::Button::new(tr("Reset"));
        if ui.add_enabled(!filters.is_neutral(), reset).clicked() {
            self.edit_layer(id, |l| l.filters = Filters::default());
        }
    }

    fn show_mask(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let Some(mask) = &layer.mask else {
            ui.weak(tr("Hides parts of the layer without deleting them."));
            if ui.button(tr("Add mask")).clicked() {
                self.add_mask(id);
            }
            return;
        };
        let mut enabled = mask.enabled;
        ui.checkbox(&mut enabled, tr("Use the mask"));
        ui.checkbox(
            &mut self.paints_mask,
            tr("Brush and eraser change the mask"),
        );
        ui.horizontal(|ui| {
            if ui.button(tr("Hide all")).clicked() {
                self.reset_mask(id, true);
            }
            if ui.button(tr("Show all")).clicked() {
                self.reset_mask(id, false);
            }
            if ui.button(tr("Remove")).clicked() {
                self.paints_mask = false;
                self.edit_layer(id, |layer| layer.mask = None);
            }
        });
        if enabled != mask.enabled {
            self.edit_layer(id, |layer| {
                if let Some(mask) = &mut layer.mask {
                    mask.enabled = enabled;
                }
            });
        }
    }

    fn reset_mask(&mut self, id: LayerId, starts_hidden: bool) {
        self.edit_layer(id, |layer| {
            if let Some(mask) = &mut layer.mask {
                mask.strokes.clear();
                mask.starts_hidden = starts_hidden;
            }
        });
    }

    fn show_text(&mut self, ui: &mut Ui, layer: &Layer) {
        let LayerContent::Text(before) = &layer.content else {
            return;
        };
        let mut text = before.clone();
        let mut is_done = false;
        let mut output = egui::TextEdit::multiline(&mut text.text)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .show(ui);
        let field = output.response;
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
            egui::ComboBox::from_id_salt("font")
                .selected_text(&text.font)
                .width(150.0)
                .show_ui(ui, |ui| {
                    for font in &self.fonts {
                        ui.selectable_value(&mut text.font, font.clone(), font);
                    }
                });
            let size = egui::DragValue::new(&mut text.size)
                .range(4.0..=2000.0)
                .max_decimals(0)
                .suffix(" px");
            let size = ui.add(size);
            is_done |= size.drag_stopped() || size.lost_focus();
        });
        ui.horizontal(|ui| {
            color_button(ui, &mut text.color);
            if icon_button(ui, icon::TEXT_B, tr("Bold"), text.bold) {
                text.bold = !text.bold;
            }
            if icon_button(ui, icon::TEXT_ITALIC, tr("Italic"), text.italic) {
                text.italic = !text.italic;
            }
            for (alignment, icon, hint) in [
                (Alignment::Left, icon::TEXT_ALIGN_LEFT, tr("Align left")),
                (Alignment::Center, icon::TEXT_ALIGN_CENTER, tr("Center")),
                (Alignment::Right, icon::TEXT_ALIGN_RIGHT, tr("Align right")),
            ] {
                if icon_button(ui, icon, hint, text.alignment == alignment) {
                    text.alignment = alignment;
                }
            }
        });
        if text != *before {
            let content = LayerContent::Text(text);
            self.edit_continuously(layer.id(), "text", |layer| layer.content = content);
        }
        if is_done {
            self.finish_edit();
        }
    }

    fn show_shape(&mut self, ui: &mut Ui, layer: &Layer) {
        let LayerContent::Shape(before) = &layer.content else {
            return;
        };
        let mut shape = *before;
        let is_line = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow);
        let mut is_done = false;
        ui.horizontal(|ui| {
            color_button(ui, &mut shape.color);
            if !is_line {
                let mut is_filled = shape.stroke_width.is_none();
                if ui.checkbox(&mut is_filled, tr("Filled")).changed() {
                    shape.stroke_width = (!is_filled).then_some(self.settings.shape_stroke);
                }
            }
            if let Some(width) = &mut shape.stroke_width {
                ui.label(tr("Thickness"));
                let width = ui.add(egui::DragValue::new(width).range(1.0..=500.0).suffix(" px"));
                is_done |= width.drag_stopped() || width.lost_focus();
            }
        });
        if shape != *before {
            let content = LayerContent::Shape(shape);
            self.edit_continuously(layer.id(), "shape style", |layer| layer.content = content);
        }
        if is_done {
            self.finish_edit();
        }
    }

    fn edit_layer(&mut self, id: LayerId, change: impl FnOnce(&mut Layer)) {
        self.edit(|document| {
            if let Some(layer) = document.layer_mut(id) {
                change(layer);
            }
        });
    }

    /// A slider in percent.
    #[expect(
        clippy::too_many_arguments,
        reason = "all of them differ for every slider"
    )]
    fn slider(
        &mut self,
        ui: &mut Ui,
        id: LayerId,
        what: &'static str,
        value: f32,
        min: f32,
        label: &str,
        change: impl FnOnce(&mut Layer, f32),
    ) {
        let mut value = value;
        let response = percent_slider(ui, &mut value, min, label);
        self.apply_slider(&response, id, what, |layer| change(layer, value));
    }

    fn apply_slider(
        &mut self,
        response: &egui::Response,
        id: LayerId,
        what: &'static str,
        change: impl FnOnce(&mut Layer),
    ) {
        if response.changed() {
            self.edit_continuously(id, what, change);
        }
        if response.drag_stopped() || response.lost_focus() {
            self.finish_edit();
        }
    }
}

fn blend_name(blend: BlendMode) -> &'static str {
    match blend {
        BlendMode::Normal => tr("Normal"),
        BlendMode::Multiply => tr("Multiply"),
        BlendMode::Screen => tr("Screen"),
        BlendMode::Overlay => tr("Overlay"),
        BlendMode::Darken => tr("Darken"),
        BlendMode::Lighten => tr("Lighten"),
    }
}

fn percent_slider(ui: &mut Ui, value: &mut f32, min: f32, label: &str) -> egui::Response {
    let mut percent = *value * 100.0;
    let response = ui.add(
        egui::Slider::new(&mut percent, min * 100.0..=100.0)
            .fixed_decimals(0)
            .text(label),
    );
    if response.changed() {
        *value = percent / 100.0;
    }
    response
}

fn color_button(ui: &mut Ui, color: &mut Rgba8) {
    let mut picked = color.0;
    if ui
        .color_edit_button_srgba_unmultiplied(&mut picked)
        .changed()
    {
        *color = Rgba8(picked);
    }
}

fn icon_button(ui: &mut Ui, icon: &str, hint: &str, selected: bool) -> bool {
    let label = RichText::new(icon).size(18.0);
    let button = egui::Button::selectable(selected, label).min_size([32.0, 30.0].into());
    ui.add(button).on_hover_text(hint).clicked()
}
