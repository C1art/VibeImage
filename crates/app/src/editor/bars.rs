//! The bars around the canvas: actions, tools and the options of the current tool.

use document::{FlipAxis, ShapeKind};
use egui::{Align as UiAlign, Align2, Layout, Ui, Vec2};
use egui_phosphor::regular as icon;
use pixels::QuarterTurn;

use super::{
    Close, Editor, EditorAction,
    background::has_background,
    color::color_button,
    commands::{Align, ObscureKind},
    content::shape_name,
    geometry::area_with_aspect,
    keys::ZOOM_STEP,
    tool::{ASPECTS, MAX_BRUSH, Selector, Tool},
    widgets::{SliderRow, enabled_icon_button, icon_button, menu_entry, size_text},
};
use crate::language::tr;

impl Editor {
    pub fn show(&mut self, ui: &mut Ui, notice: Option<&str>) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        egui::Panel::top("editor bar")
            .exact_size(44.0)
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(UiAlign::Center), |ui| {
                    self.show_top_bar(ui, &mut actions);
                });
            });
        egui::Panel::top("tool options")
            .exact_size(40.0)
            .show(ui, |ui| {
                // Long rows of options can be scrolled in narrow windows.
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(UiAlign::Center), |ui| {
                            ui.set_min_height(38.0);
                            self.show_tool_options(ui);
                        });
                    });
            });
        egui::Panel::left("tools")
            .exact_size(48.0)
            .resizable(false)
            .show(ui, |ui| self.show_tools(ui));
        egui::Panel::right("layers")
            .exact_size(300.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                self.show_layers(ui, &mut actions);
                if let Some(layer) = self.selected_layer().cloned() {
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("properties")
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            // Leaves room for the scroll bar.
                            ui.set_max_width(ui.available_width() - 8.0);
                            self.show_properties(ui, &layer);
                        });
                }
            });
        self.show_canvas(ui);
        if let Some(notice) = notice {
            egui::Area::new(egui::Id::unique("editor notice"))
                .fixed_pos(self.canvas_rect.center_bottom() - Vec2::new(0.0, 24.0))
                .pivot(Align2::CENTER_BOTTOM)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.add(egui::Label::new(notice).extend());
                    });
                });
        }
        self.show_dialog(ui.ctx(), &mut actions);
        self.show_help(ui.ctx());
        actions
    }

    fn show_tools(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        for tool in Tool::ALL {
            let hint = format!("{} ({})\n{}", tool.name(), tool.key().name(), tool.hint());
            if icon_button(ui, tool.icon(), &hint, self.tool == tool) {
                self.set_tool(tool);
            }
        }
        ui.separator();
        ui.vertical_centered(|ui| {
            let recent = &mut self.settings.recent_colors;
            let hint = tr("Color for painting, filling, text and shapes");
            color_button(ui, &mut self.settings.color, recent, hint);
        });
    }

    fn show_top_bar(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        if icon_button(ui, icon::ARROW_LEFT, tr("Back to viewing"), false) {
            actions.extend(self.request_close(Close::Editor));
        }
        ui.separator();
        let (can_undo, can_redo) = (self.history.can_undo(), self.history.can_redo());
        if enabled_icon_button(ui, can_undo, icon::ARROW_U_UP_LEFT, tr("Undo (Ctrl+Z)")) {
            self.undo();
        }
        if enabled_icon_button(ui, can_redo, icon::ARROW_U_UP_RIGHT, tr("Redo (Ctrl+Y)")) {
            self.redo();
        }
        ui.separator();
        ui.menu_button(tr("Image"), |ui| self.show_image_menu(ui, actions));
        ui.menu_button(tr("Edit"), |ui| self.show_edit_menu(ui, actions));
        ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
            let export =
                egui::Button::new(format!("{} {}", icon::EXPORT, tr("Export"))).selected(true);
            let hint = tr("Save as an image (Ctrl+E)");
            if ui.add(export).on_hover_text(hint).clicked() {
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
            if icon_button(ui, icon::QUESTION, tr("Shortcuts (F1)"), self.shows_help) {
                self.shows_help = true;
            }
            ui.separator();
            self.show_zoom(ui);
            ui.separator();
            let size = self.document().canvas();
            ui.weak(size_text(size.width, size.height))
                .on_hover_text(tr("Size of the canvas"));
            let mark = if self.has_unsaved_changes() { "*" } else { "" };
            let title = format!("{}{mark}", self.name);
            ui.add(egui::Label::new(title).truncate().selectable(false));
        });
    }

    /// Laid out from right to left.
    fn show_zoom(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let center = self.view.center();
        if icon_button(ui, icon::PLUS, tr("Zoom in (+)"), false) {
            self.view.zoom_by(ZOOM_STEP, center);
        }
        let zoom = format!("{:.0}%", self.view.scale() * 100.0);
        let zoom = egui::Button::new(zoom)
            .frame(false)
            .min_size([48.0, 30.0].into());
        let hint = tr("Switch between fit (0) and 100% (1)");
        if ui.add(zoom).on_hover_text(hint).clicked() {
            self.view.toggle_actual_size(center);
        }
        if icon_button(ui, icon::MINUS, tr("Zoom out (-)"), false) {
            self.view.zoom_by(1.0 / ZOOM_STEP, center);
        }
        ui.spacing_mut().item_spacing.x = 8.0;
    }

    fn show_image_menu(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.set_min_width(230.0);
        if menu_entry(ui, true, icon::RESIZE, tr("Resize image…"), "") {
            self.open_resize_image();
        }
        if menu_entry(ui, true, icon::FRAME_CORNERS, tr("Resize canvas…"), "") {
            self.open_resize_canvas();
        }
        let has_layers = !self.document().layers().is_empty();
        let fit = tr("Fit canvas to layers");
        if menu_entry(ui, has_layers, icon::ARROWS_OUT, fit, "") {
            self.fit_canvas();
        }
        let has_selection = self.selection.is_some();
        if menu_entry(ui, has_selection, icon::CROP, tr("Crop to selection"), "") {
            self.crop_to_selection();
        }
        ui.separator();
        let left = tr("Rotate left");
        if menu_entry(ui, true, icon::ARROW_COUNTER_CLOCKWISE, left, "") {
            self.rotate_canvas(QuarterTurn::ThreeQuarters);
        }
        if menu_entry(ui, true, icon::ARROW_CLOCKWISE, tr("Rotate right"), "") {
            self.rotate_canvas(QuarterTurn::Quarter);
        }
        let horizontally = tr("Flip horizontally");
        if menu_entry(ui, true, icon::FLIP_HORIZONTAL, horizontally, "") {
            self.flip_canvas(FlipAxis::Horizontal);
        }
        if menu_entry(ui, true, icon::FLIP_VERTICAL, tr("Flip vertically"), "") {
            self.flip_canvas(FlipAxis::Vertical);
        }
        ui.separator();
        let can_remove = self.selected_layer().is_some_and(has_background);
        let remove = tr("Remove background…");
        if menu_entry(ui, can_remove, icon::USER_FOCUS, remove, "") {
            self.open_background_removal();
        }
        let has_several = self.document().layers().len() > 1;
        if menu_entry(ui, has_several, icon::STACK, tr("Merge all layers"), "") {
            actions.push(self.merge_all());
        }
    }

    fn show_edit_menu(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.set_min_width(230.0);
        let has_layer = self.selected.is_some();
        let has_selection = self.selection.is_some();
        if menu_entry(ui, has_layer, icon::SCISSORS, tr("Cut"), "Ctrl+X") {
            actions.extend(self.cut());
        }
        if menu_entry(ui, has_layer, icon::COPY, tr("Copy"), "Ctrl+C") {
            actions.extend(self.copy());
        }
        let copy_all = tr("Copy all layers");
        if menu_entry(ui, true, icon::STACK, copy_all, "Ctrl+Shift+C") {
            actions.extend(self.copy_visible());
        }
        if menu_entry(ui, true, icon::CLIPBOARD, tr("Paste"), "Ctrl+V") {
            actions.push(EditorAction::Paste);
        }
        ui.separator();
        let select_all = tr("Select all");
        if menu_entry(ui, true, icon::SELECTION_ALL, select_all, "Ctrl+A") {
            self.select_all();
        }
        let deselect = tr("Deselect");
        if menu_entry(ui, has_selection, icon::SELECTION_SLASH, deselect, "Ctrl+D") {
            self.selection = None;
        }
        let invert = tr("Invert the selection");
        if menu_entry(ui, true, icon::SELECTION_INVERSE, invert, "Ctrl+Shift+I") {
            self.invert_selection();
        }
    }

    fn show_tool_options(&mut self, ui: &mut Ui) {
        match self.tool {
            Tool::Move => self.show_move_options(ui),
            Tool::Select => self.show_select_options(ui),
            Tool::Crop => self.show_crop_options(ui),
            Tool::Brush | Tool::Eraser | Tool::Clone | Tool::Heal => self.show_brush_options(ui),
            Tool::Text => {
                self.show_color(ui);
                ui.weak(tr(
                    "Click where the text should go, or on text to change it.",
                ));
            }
            Tool::Shape => self.show_shape_options(ui),
            Tool::Picker => {
                self.show_color(ui);
                ui.weak(tr("Click on the image to pick its color."));
            }
            Tool::Hand => {
                ui.weak(tr(
                    "Drag to move the view. Holding Space does the same with any tool.",
                ));
            }
        }
    }

    fn show_color(&mut self, ui: &mut Ui) {
        let recent = &mut self.settings.recent_colors;
        color_button(ui, &mut self.settings.color, recent, tr("Change the color"));
    }

    fn show_move_options(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let is_selected = self.selected_layer().is_some();
        for (align, symbol, hint) in [
            (Align::Left, icon::ALIGN_LEFT, tr("Move to the left edge")),
            (
                Align::Center,
                icon::ALIGN_CENTER_HORIZONTAL,
                tr("Center between left and right"),
            ),
            (
                Align::Right,
                icon::ALIGN_RIGHT,
                tr("Move to the right edge"),
            ),
            (Align::Top, icon::ALIGN_TOP, tr("Move to the top edge")),
            (
                Align::Middle,
                icon::ALIGN_CENTER_VERTICAL,
                tr("Center between top and bottom"),
            ),
            (
                Align::Bottom,
                icon::ALIGN_BOTTOM,
                tr("Move to the bottom edge"),
            ),
        ] {
            if enabled_icon_button(ui, is_selected, symbol, hint) {
                self.align(align);
            }
        }
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.separator();
        ui.checkbox(&mut self.settings.snaps, tr("Snapping"))
            .on_hover_text(tr(
                "Layers line up with the canvas and each other. Hold Ctrl for the opposite.",
            ));
        ui.separator();
        ui.weak(if is_selected {
            tr("Drag to move. Shift: straight, or free proportions.")
        } else {
            tr("Click a layer to select it.")
        });
    }

    fn show_select_options(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 4.0;
        let settings = &mut self.settings;
        for (selector, icon, hint) in [
            (Selector::Rectangle, icon::RECTANGLE_DASHED, tr("Rectangle")),
            (Selector::Ellipse, icon::CIRCLE_DASHED, tr("Ellipse")),
            (Selector::Freeform, icon::LASSO, tr("Freeform")),
            (
                Selector::Wand,
                icon::MAGIC_WAND,
                tr("Similar colors around the place you click"),
            ),
        ] {
            if icon_button(ui, icon, hint, settings.selector == selector) {
                settings.selector = selector;
            }
        }
        if settings.selector == Selector::Wand {
            let hint = tr("How different the colors may be");
            SliderRow::percent(tr("Tolerance"), hint, 0.0, 0.12)
                .show_in_bar(ui, &mut settings.tolerance);
            ui.checkbox(&mut settings.wand_everywhere, tr("Everywhere"))
                .on_hover_text(tr("Also select places that aren't connected"));
        }
        ui.separator();
        if self.selection.is_none() {
            ui.weak(tr(
                "Drag to select. Shift adds to a selection, Alt removes.",
            ));
            return;
        }
        let has_layer = self.selected.is_some();
        self.show_color(ui);
        let hint = tr("Fill with the color");
        if enabled_icon_button(ui, has_layer, icon::PAINT_BUCKET, hint) {
            self.fill_selection();
        }
        let hint = tr("Pixelate, to make it unrecognizable");
        if enabled_icon_button(ui, has_layer, icon::CHECKERBOARD, hint) {
            self.obscure_selection(ObscureKind::Pixelate);
        }
        if enabled_icon_button(ui, has_layer, icon::DROP_HALF, tr("Blur the area")) {
            self.obscure_selection(ObscureKind::Blur);
        }
        if enabled_icon_button(ui, has_layer, icon::ERASER, tr("Clear the area (Del)")) {
            self.delete();
        }
        ui.separator();
        if icon_button(ui, icon::CROP, tr("Crop to selection"), false) {
            self.crop_to_selection();
        }
        let hint = tr("Invert the selection (Ctrl+Shift+I)");
        if icon_button(ui, icon::SELECTION_INVERSE, hint, false) {
            self.invert_selection();
        }
        if icon_button(ui, icon::SELECTION_SLASH, tr("Deselect (Ctrl+D)"), false) {
            self.selection = None;
        }
    }

    fn show_brush_options(&mut self, ui: &mut Ui) {
        let (tool, paints_mask) = (self.tool, self.paints_mask);
        if tool == Tool::Brush && !paints_mask {
            self.show_color(ui);
        }
        let settings = &mut self.settings;
        let mut size = SliderRow::length(
            tr("Size"),
            tr("Diameter in pixels. The keys [ and ] change it too"),
            MAX_BRUSH,
            24.0,
        );
        size.min = 1.0;
        size.decimals = 0;
        size.logarithmic = Some(1.0);
        size.show_in_bar(ui, &mut settings.brush_diameter);
        SliderRow::percent(tr("Hardness"), tr("How sharp the edge is"), 0.0, 0.8)
            .show_in_bar(ui, &mut settings.brush_hardness);
        SliderRow::percent(tr("Opacity"), tr("How strong each stroke is"), 0.01, 1.0)
            .show_in_bar(ui, &mut settings.brush_opacity);
        ui.separator();
        if self.selected_layer().is_some_and(|layer| !layer.visible) {
            let color = ui.visuals().warn_fg_color;
            ui.colored_label(
                color,
                format!("{} {}", icon::WARNING, tr("This layer is hidden")),
            );
        } else if self.selection.is_some() {
            ui.weak(tr("Only the selected area changes"));
        } else if tool == Tool::Clone {
            ui.weak(if self.clone_source.is_none() {
                tr("Click the place to copy from")
            } else {
                tr("Alt+click to copy from another place")
            });
        } else if tool != Tool::Heal && paints_mask {
            ui.weak(if tool == Tool::Brush {
                tr("Mask: painting shows the layer again")
            } else {
                tr("Mask: erasing hides the layer")
            });
        } else if tool == Tool::Heal {
            ui.weak(tr("Paint over what should disappear"));
        } else {
            ui.weak(tr("Shift+click: straight line"));
        }
    }

    fn show_shape_options(&mut self, ui: &mut Ui) {
        self.show_color(ui);
        let settings = &mut self.settings;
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
            let hint = tr("How thick the line is, in pixels");
            let mut row = SliderRow::length(tr("Thickness"), hint, 100.0, 6.0);
            row.min = 1.0;
            row.decimals = 0;
            row.logarithmic = Some(1.0);
            row.show_in_bar(ui, &mut settings.shape_stroke);
        }
        ui.separator();
        ui.weak(if is_line {
            tr("Drag to draw. Shift: straight or at an even angle")
        } else {
            tr("Drag to draw. Shift: equal sides")
        });
    }

    fn show_crop_options(&mut self, ui: &mut Ui) {
        let before = self.settings.aspect;
        ui.label(tr("Proportions"));
        egui::ComboBox::from_id_salt("aspect")
            .selected_text(tr(ASPECTS[before].0))
            .width(80.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                for (index, (name, _)) in ASPECTS.iter().enumerate() {
                    ui.selectable_value(&mut self.settings.aspect, index, tr(name));
                }
            });
        let aspect = ASPECTS[self.settings.aspect].1;
        if self.settings.aspect != before
            && let (Some(area), Some(aspect)) = (self.crop, aspect.ratio(self.document().canvas()))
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
        let row = SliderRow {
            label: tr("Straighten"),
            hint: tr("Turns the picture until the horizon is level"),
            min: -45.0,
            max: 45.0,
            default: 0.0,
            factor: 1.0,
            decimals: 1,
            suffix: "°",
            logarithmic: None,
        };
        row.show_in_bar(ui, &mut straighten);
        self.set_straighten(straighten);
        if let Some(size) = self.crop.map(|area| area.size()) {
            ui.weak(size_text(size.width, size.height));
        }
        let apply = egui::Button::new(tr("Apply")).selected(true);
        if ui.add(apply).on_hover_text("Enter").clicked() {
            self.apply_crop();
        }
        if ui.button(tr("Cancel")).on_hover_text("Esc").clicked() {
            self.set_tool(Tool::Move);
        }
    }
}
