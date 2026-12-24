//! The list of layers.

use document::{Layer, LayerContent};
use egui::{Align, Color32, Layout, Rect, RichText, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use super::{
    Editor, EditorAction,
    background::has_background,
    widgets::{enabled_icon_button, icon_button},
};
use crate::language::tr;
use crate::ui::parts::menu_entry;

const ROW_HEIGHT: f32 = 40.0;
const ROW_SPACING: f32 = 2.0;
const THUMBNAIL_SIDE: f32 = 32.0;
/// The list scrolls by itself, so that the settings of the layer stay in reach.
const MAX_ROWS: f32 = 6.5;

impl Editor {
    pub(super) fn show_layers(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        self.load_thumbnails(ui.ctx());
        self.show_layer_buttons(ui, actions);
        ui.add_space(4.0);

        let layers = self.document().layers().to_vec();
        if layers.is_empty() {
            ui.weak(tr("No layers yet. Add an image or start painting."));
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("layer list")
            .max_height((ROW_HEIGHT + ROW_SPACING) * MAX_ROWS)
            .show(ui, |ui| self.show_layer_rows(ui, &layers, actions));
    }

    fn show_layer_buttons(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        let index = self.selected.and_then(|id| self.document().index_of(id));
        let top = self.document().layers().len().saturating_sub(1);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, icon::IMAGE, tr("Add an image (Ctrl+O)")) {
                actions.push(EditorAction::AddImages);
            }
            if icon_button(ui, icon::PLUS, tr("New empty layer (Ctrl+Shift+N)")) {
                self.add_paint_layer();
            }
            let is_selected = index.is_some();
            if enabled_icon_button(ui, is_selected, icon::COPY, tr("Duplicate (Ctrl+J)")) {
                self.duplicate();
            }
            let can_rise = index.is_some_and(|index| index < top);
            if enabled_icon_button(ui, can_rise, icon::CARET_UP, tr("Move up (Ctrl+])")) {
                self.move_selected(1);
            }
            let can_sink = index.is_some_and(|index| index > 0);
            if enabled_icon_button(ui, can_sink, icon::CARET_DOWN, tr("Move down (Ctrl+[)")) {
                self.move_selected(-1);
            }
            let hint = tr("Merge with the layer below");
            if enabled_icon_button(ui, can_sink, icon::ARROWS_MERGE, hint) {
                actions.extend(self.merge_down());
            }
            if enabled_icon_button(ui, is_selected, icon::TRASH, tr("Delete layer")) {
                self.delete_layer();
            }
        });
    }

    fn show_layer_rows(&mut self, ui: &mut Ui, layers: &[Layer], actions: &mut Vec<EditorAction>) {
        ui.spacing_mut().item_spacing.y = ROW_SPACING;
        let top = ui.cursor().min.y;
        let mut drop = None;
        for layer in layers.iter().rev() {
            if let Some(pointer) = self.show_layer_row(ui, layer, actions) {
                drop = Some((layer.id(), pointer));
            }
        }
        let Some((id, pointer)) = drop else { return };
        let last = layers.len() - 1;
        let row_step = ROW_HEIGHT + ROW_SPACING;
        let row = ((pointer.y - top) / row_step).clamp(0.0, last as f32) as usize;
        // The list shows the topmost layer first.
        let (target, before) = (last - row, self.document().index_of(id));
        if ui.input(|input| input.pointer.any_released()) {
            if before != Some(target) {
                self.edit(|document| document.move_layer(id, target));
            }
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // The line shows between which layers it would go.
        let goes_down = before.is_some_and(|before| target < before);
        let y = top + (row + usize::from(goes_down)) as f32 * row_step - ROW_SPACING / 2.0;
        let color = style::accent();
        let line = ui.min_rect().x_range();
        ui.painter().hline(line, y, (2.5, color));
    }

    /// Returns the pointer position while the row is being dragged, and when it is dropped.
    fn show_layer_row(
        &mut self,
        ui: &mut Ui,
        layer: &Layer,
        actions: &mut Vec<EditorAction>,
    ) -> Option<egui::Pos2> {
        let id = layer.id();
        let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let is_selected = self.selected == Some(id);
        if is_selected {
            let stroke = egui::Stroke::new(1.0, style::accent());
            let fill = style::accent().gamma_multiply(0.25);
            ui.painter()
                .rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, 8.0, style::HOVER);
        }
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            self.select_layer(Some(id));
        }
        if response.double_clicked() {
            self.start_renaming();
        }
        response.context_menu(|ui| self.show_layer_menu(ui, actions));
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
        let hint = tr("Show or hide this layer");
        if row.add(eye).on_hover_text(hint).clicked() {
            self.edit_layer(id, |layer| layer.visible = !layer.visible);
        }
        self.show_thumbnail(&mut row, layer);
        self.show_name(&mut row, layer);
        (response.dragged() || response.drag_stopped())
            .then(|| response.interact_pointer_pos())
            .flatten()
    }

    fn show_thumbnail(&self, row: &mut Ui, layer: &Layer) {
        let (rect, _) = row.allocate_exact_size(Vec2::splat(THUMBNAIL_SIDE), Sense::hover());
        row.painter()
            .rect_filled(rect, 3.0, row.visuals().extreme_bg_color);
        let symbol = match layer.content {
            LayerContent::Text(_) => Some(icon::TEXT_T),
            _ => None,
        };
        match self.thumbnails.get(&layer.id()) {
            // Text would be too small to recognize.
            Some(texture) if symbol.is_none() => {
                let size = texture.resolution_vec2();
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                let place = Rect::from_center_size(rect.center(), size * scale);
                let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                let tint = if layer.visible {
                    Color32::WHITE
                } else {
                    Color32::from_white_alpha(80)
                };
                row.painter().image(texture.id(), place, whole, tint);
            }
            _ => {
                row.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    symbol.unwrap_or_default(),
                    egui::FontId::proportional(18.0),
                    row.visuals().text_color(),
                );
            }
        }
    }

    fn show_name(&mut self, row: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let is_renamed = |(renamed, _): &&mut (_, String)| *renamed == id;
        let Some((_, name)) = self.renaming.as_mut().filter(is_renamed) else {
            row.with_layout(Layout::right_to_left(Align::Center), |row| {
                if let Some(mask) = &layer.mask {
                    let symbol = RichText::new(icon::CIRCLE_HALF).size(16.0);
                    let symbol = if mask.enabled { symbol } else { symbol.weak() };
                    row.label(symbol).on_hover_text(tr("Has a mask"));
                }
                let name = RichText::new(&layer.name).color(if layer.visible {
                    style::TEXT
                } else {
                    style::TEXT_DIM
                });
                row.with_layout(Layout::left_to_right(Align::Center), |row| {
                    row.add(egui::Label::new(name).truncate().selectable(false));
                });
            });
            return;
        };
        let field = row.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
        if field.lost_focus() {
            let name = name.trim().to_owned();
            self.renaming = None;
            if !name.is_empty() && !row.input(|input| input.key_pressed(egui::Key::Escape)) {
                self.edit_layer(id, |layer| layer.name = name);
            }
        } else if !field.has_focus() {
            field.request_focus();
        }
    }

    pub(super) fn start_renaming(&mut self) {
        self.renaming = self
            .selected_layer()
            .map(|layer| (layer.id(), layer.name.clone()));
    }

    fn show_layer_menu(&mut self, ui: &mut Ui, actions: &mut Vec<EditorAction>) {
        ui.set_min_width(200.0);
        let index = self.selected.and_then(|id| self.document().index_of(id));
        let last = self.document().layers().len().saturating_sub(1);
        let has_below = index.is_some_and(|index| index > 0);
        let has_above = index.is_some_and(|index| index < last);
        if menu_entry(ui, true, icon::TEXTBOX, tr("Rename"), "F2") {
            self.start_renaming();
        }
        if menu_entry(ui, true, icon::COPY, tr("Duplicate"), "Ctrl+J") {
            self.duplicate();
        }
        ui.separator();
        let can_remove = self.selected_layer().is_some_and(has_background);
        let remove = tr("Remove background…");
        if menu_entry(ui, can_remove, icon::USER_FOCUS, remove, "") {
            self.open_background_removal();
        }
        ui.separator();
        let to_top = tr("Move to the top");
        if menu_entry(ui, has_above, icon::ARROW_LINE_UP, to_top, "") {
            self.move_selected(isize::MAX);
        }
        let to_bottom = tr("Move to the bottom");
        if menu_entry(ui, has_below, icon::ARROW_LINE_DOWN, to_bottom, "") {
            self.move_selected(isize::MIN + 1);
        }
        let merge = tr("Merge with the layer below");
        if menu_entry(ui, has_below, icon::ARROWS_MERGE, merge, "") {
            actions.extend(self.merge_down());
        }
        ui.separator();
        if menu_entry(ui, true, icon::TRASH, tr("Delete layer"), "") {
            self.delete_layer();
        }
    }

    fn load_thumbnails(&mut self, context: &egui::Context) {
        for (id, image) in std::mem::take(&mut self.new_thumbnails) {
            let size = [image.size().width as usize, image.size().height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_bytes());
            let texture = context.load_texture("layer", image, egui::TextureOptions::LINEAR);
            self.thumbnails.insert(id, texture);
        }
    }
}
