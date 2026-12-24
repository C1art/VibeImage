//! The bars around the canvas: actions, tools and the options of the current tool.

use document::{FlipAxis, ShapeKind};
use egui::{
    Align as UiAlign, Label, Layout, Margin, Panel, Popup, RichText, ScrollArea, Ui,
    scroll_area::ScrollBarVisibility,
};
use egui_phosphor::regular as icon;
use pixels::QuarterTurn;
use style::Kind;

use super::{
    Close, Editor, EditorAction,
    background::has_background,
    color::color_button,
    commands::{Align, ObscureKind},
    content::shape_name,
    geometry::area_with_aspect,
    keys::ZOOM_STEP,
    tool::{ASPECTS, MAX_BRUSH, Selector, Tool},
    widgets::{SliderRow, enabled_icon_button, icon_button, icon_choice, size_text},
};
use crate::language::tr;
use crate::{command::Command, ui::parts::menu_entry};

const HEADER_HEIGHT: f32 = 48.0;
const OPTIONS_HEIGHT: f32 = 44.0;
const ACTIONS_HEIGHT: f32 = 52.0;

impl Editor {
    pub fn show(&mut self, ui: &mut Ui) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        let in_row = |ui: &mut Ui, content: &mut dyn FnMut(&mut Ui)| {
            ui.with_layout(Layout::left_to_right(UiAlign::Center), content);
        };
        Panel::top("editor header")
            .exact_size(HEADER_HEIGHT)
            .frame(style::bar_frame())
            .show(ui, |ui| {
                in_row(ui, &mut |ui| self.show_header(ui, &mut actions))
            });
        Panel::bottom("editor actions")
            .exact_size(ACTIONS_HEIGHT)
            .frame(style::bar_frame())
            .show(ui, |ui| {
                in_row(ui, &mut |ui| self.show_actions(ui, &mut actions));
            });
        let width = (ui.available_width() * 0.27).clamp(280.0, 340.0);
        Panel::right("inspector")
            .exact_size(width)
            .resizable(false)
            .frame(style::bar_frame().inner_margin(Margin::symmetric(14, 12)))
            .show(ui, |ui| self.show_inspector(ui, &mut actions));
        Panel::top("tool options")
            .exact_size(OPTIONS_HEIGHT)
            .frame(style::bar_frame())
            .show(ui, |ui| {
                // Long rows of options can be scrolled in narrow windows.
                ScrollArea::horizontal()
                    .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                    .show(ui, |ui| {
                        in_row(ui, &mut |ui| {
                            ui.set_min_height(OPTIONS_HEIGHT - 2.0);
                            self.show_tool_options(ui);
                        });
                    });
            });
        Panel::left("tools")
            .exact_size(52.0)
            .resizable(false)
            .frame(style::bar_frame().inner_margin(Margin::symmetric(8, 8)))
            .show(ui, |ui| self.show_tools(ui));
        self.show_canvas(ui);
        self.show_dialog(ui.ctx(), &mut actions);
        actions
    }

    fn show_inspector(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        style::section_title(ui, tr("Layers"));
        self.show_layers(ui, actions);
        let Some(layer) = self.selected_layer().cloned() else {
            return;
        };
        ui.separator();
        ScrollArea::vertical()
            .id_salt("properties")
            .auto_shrink(false)
            .show(ui, |ui| {
                // Leaves room for the scroll bar.
                ui.set_max_width(ui.available_width() - 8.0);
                self.show_properties(ui, &layer, actions);
            });
    }

    fn show_tools(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        for tool in Tool::ALL {
            let hint = format!("{} ({})\n{}", tool.name(), tool.key().name(), tool.hint());
            let is_current = self.tool == tool;
            if style::icon_toggle(ui, tool.icon(), 34.0, is_current, &hint).clicked() {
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

    fn show_header(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        let back = Some(icon::ARROW_LEFT.into());
        if style::button(ui, Kind::Ghost, back, tr("Viewer"))
            .on_hover_text(tr("Back to viewing (Ctrl+W)"))
            .clicked()
        {
            actions.extend(self.request_close(Close::Editor));
        }
        ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_button(ui, icon::GEAR_SIX, tr("Settings (Ctrl+,)")) {
                actions.push(EditorAction::Run(Command::ToggleSettings));
            }
            if icon_button(ui, icon::KEYBOARD, tr("Shortcuts (F1)")) {
                actions.push(EditorAction::Run(Command::ToggleShortcuts));
            }
            if icon_button(ui, icon::FOLDER_OPEN, tr("Add an image (Ctrl+O)")) {
                actions.push(EditorAction::AddImages);
            }
            style::separator(ui);
            let edit = style::button(ui, Kind::Ghost, None, tr("Edit"));
            Popup::menu(&edit).show(|ui| self.show_edit_menu(ui, actions));
            let image = style::button(ui, Kind::Ghost, None, tr("Image"));
            Popup::menu(&image).show(|ui| self.show_image_menu(ui, actions));
            ui.with_layout(Layout::left_to_right(UiAlign::Center), |ui| {
                ui.add_space(8.0);
                let mark = if self.has_unsaved_changes() { " *" } else { "" };
                let title = RichText::new(format!("{}{mark}", self.name)).size(14.5);
                let title = Label::new(title.strong()).truncate().selectable(false);
                ui.add(title);
            });
        });
    }

    /// The bar at the bottom.
    fn show_actions(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (can_undo, can_redo) = (self.history.can_undo(), self.history.can_redo());
        if enabled_icon_button(ui, can_undo, icon::ARROW_U_UP_LEFT, tr("Undo (Ctrl+Z)")) {
            self.undo();
        }
        if enabled_icon_button(ui, can_redo, icon::ARROW_U_UP_RIGHT, tr("Redo (Ctrl+Y)")) {
            self.redo();
        }
        style::separator(ui);
        let size = self.document().canvas();
        style::value_chip(ui, &size_text(size.width, size.height))
            .on_hover_text(tr("Size of the canvas"));
        ui.with_layout(Layout::right_to_left(UiAlign::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let export = Some(icon::EXPORT.into());
            if style::button(ui, Kind::Primary, export, tr("Export"))
                .on_hover_text(tr("Save as an image (Ctrl+E)"))
                .clicked()
            {
                self.open_export();
            }
            let save = Some(icon::FLOPPY_DISK.into());
            if style::button(ui, Kind::Secondary, save, tr("Save project"))
                .on_hover_text(tr("Keep all layers in a project file (Ctrl+S)"))
                .clicked()
            {
                actions.push(EditorAction::SaveProject {
                    choose_path: false,
                    close: None,
                });
            }
            ui.spacing_mut().item_spacing.x = 4.0;
            style::separator(ui);
            self.show_zoom(ui);
        });
    }

    /// Laid out from right to left.
    fn show_zoom(&mut self, ui: &mut Ui) {
        let center = self.view.center();
        if icon_button(ui, icon::PLUS, tr("Zoom in (+)")) {
            self.view.zoom_by(ZOOM_STEP, center);
        }
        let zoom = format!("{:.0}%", self.view.scale() * 100.0);
        let hint = tr("Switch between fit (0) and 100% (1)");
        if style::pill_button(ui, &zoom, 58.0, hint).clicked() {
            self.view.toggle_actual_size(center);
        }
        if icon_button(ui, icon::MINUS, tr("Zoom out (-)")) {
            self.view.zoom_by(1.0 / ZOOM_STEP, center);
        }
    }

    fn show_image_menu(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.set_width(270.0);
        ui.spacing_mut().item_spacing.y = 2.0;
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
        ui.set_width(270.0);
        ui.spacing_mut().item_spacing.y = 2.0;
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
        style::separator(ui);
        style::toggle(ui, &mut self.settings.snaps, tr("Snapping")).on_hover_text(tr(
            "Layers line up with the canvas and each other. Hold Ctrl for the opposite.",
        ));
        style::separator(ui);
        let can_remove = self
            .selected_layer()
            .is_some_and(|layer| has_background(layer) && layer.mask.is_none());
        if can_remove {
            let icon = Some(style::Icon::Glyph(icon::USER_FOCUS));
            if style::button(ui, Kind::Ghost, icon, tr("Remove background")).clicked() {
                self.open_background_removal();
            }
            style::separator(ui);
        }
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
            if icon_choice(ui, icon, hint, settings.selector == selector) {
                settings.selector = selector;
            }
        }
        if settings.selector == Selector::Wand {
            let hint = tr("How different the colors may be");
            SliderRow::percent(tr("Tolerance"), hint, 0.0, 0.12)
                .show_in_bar(ui, &mut settings.tolerance);
            style::toggle(ui, &mut settings.wand_everywhere, tr("Everywhere"))
                .on_hover_text(tr("Also select places that aren't connected"));
        }
        style::separator(ui);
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
        style::separator(ui);
        if icon_button(ui, icon::CROP, tr("Crop to selection")) {
            self.crop_to_selection();
        }
        let hint = tr("Invert the selection (Ctrl+Shift+I)");
        if icon_button(ui, icon::SELECTION_INVERSE, hint) {
            self.invert_selection();
        }
        if icon_button(ui, icon::SELECTION_SLASH, tr("Deselect (Ctrl+D)")) {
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
        if tool == Tool::Brush && paints_mask {
            style::toggle(ui, &mut self.reveals_hidden, tr("Show hidden parts"));
        }
        style::separator(ui);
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
            if icon_choice(ui, icon, shape_name(kind), settings.shape == kind) {
                settings.shape = kind;
            }
        }
        let is_line = matches!(settings.shape, ShapeKind::Line | ShapeKind::Arrow);
        if !is_line {
            style::toggle(ui, &mut settings.shape_filled, tr("Filled"));
        }
        if is_line || !settings.shape_filled {
            let hint = tr("How thick the line is, in pixels");
            let mut row = SliderRow::length(tr("Thickness"), hint, 100.0, 6.0);
            row.min = 1.0;
            row.decimals = 0;
            row.logarithmic = Some(1.0);
            row.show_in_bar(ui, &mut settings.shape_stroke);
        }
        style::separator(ui);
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
            neutral: 0.0,
        };
        row.show_in_bar(ui, &mut straighten);
        self.set_straighten(straighten);
        if let Some(size) = self.crop.map(|area| area.size()) {
            ui.weak(size_text(size.width, size.height));
        }
        if style::button(ui, Kind::Primary, None, tr("Apply"))
            .on_hover_text("Enter")
            .clicked()
        {
            self.apply_crop();
        }
        if style::button(ui, Kind::Ghost, None, tr("Cancel"))
            .on_hover_text("Esc")
            .clicked()
        {
            self.set_tool(Tool::Move);
        }
    }
}
