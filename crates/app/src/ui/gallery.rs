//! The images of a folder as a grid, or as a strip below the current one.

use std::{collections::BTreeSet, path::Path};

use egui::{Align, Align2, Color32, Layout, Rect, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::language::tr;
use crate::tf;
use crate::{command::Command, folder::Folder, thumbnails::Thumbnails};

pub const STRIP_HEIGHT: f32 = 84.0;
const CELL: Vec2 = Vec2::new(152.0, 160.0);
const NAME_HEIGHT: f32 = 22.0;

/// The grid view of a folder.
#[derive(Debug)]
pub struct Gallery {
    /// The image that the keyboard is on.
    pub cursor: usize,
    pub selected: BTreeSet<usize>,
    columns: usize,
    follow_cursor: bool,
}

impl Gallery {
    pub fn new(cursor: usize) -> Self {
        Self {
            cursor,
            selected: BTreeSet::new(),
            columns: 1,
            follow_cursor: true,
        }
    }

    pub fn move_cursor(&mut self, columns: isize, rows: isize, count: usize) {
        let step = columns + rows * self.columns as isize;
        if let Some(target) = self.cursor.checked_add_signed(step)
            && target < count
        {
            self.cursor = target;
            self.follow_cursor = true;
        }
    }

    pub fn toggle_selected(&mut self, index: usize) {
        if !self.selected.remove(&index) {
            self.selected.insert(index);
        }
    }

    fn select_up_to(&mut self, index: usize) {
        let (from, to) = (self.cursor.min(index), self.cursor.max(index));
        self.selected.extend(from..=to);
    }
}

pub(super) fn show(
    ui: &mut Ui,
    gallery: &mut Gallery,
    folder: &Folder,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    egui::Panel::top("gallery actions")
        .exact_size(super::BAR_HEIGHT)
        .show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(4.0);
                match gallery.selected.len() {
                    0 => ui.label(tf!("{count} images", count = folder.len())),
                    count => ui.label(tf!(
                        "{count} of {total} selected",
                        count = count,
                        total = folder.len()
                    )),
                };
                if gallery.selected.is_empty() {
                    ui.weak(tr("Ctrl+click or Space selects"));
                } else if ui.button(tr("Clear")).clicked() {
                    gallery.selected.clear();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(icon::X)
                        .on_hover_text(tr("Close (Esc)"))
                        .clicked()
                    {
                        commands.push(Command::ToggleGallery);
                    }
                    let convert = egui::Button::new(format!("{} {}", icon::SWAP, tr("Convert")));
                    if ui
                        .add_enabled(folder.len() > 0, convert)
                        .on_hover_text(tr("Convert or resize the selected images, or all of them"))
                        .clicked()
                    {
                        commands.push(Command::Convert);
                    }
                });
            });
        });
    egui::CentralPanel::default().show(ui, |ui| {
        if folder.len() == 0 {
            ui.centered_and_justified(|ui| ui.weak(tr("There are no images in this folder")));
            return;
        }
        gallery.columns = ((ui.available_width() / CELL.x) as usize).max(1);
        let rows = folder.len().div_ceil(gallery.columns);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                ui.set_height(rows as f32 * CELL.y);
                let origin = ui.min_rect().min;
                let left = (ui.available_width() - gallery.columns as f32 * CELL.x) / 2.0;
                let place = |index: usize| {
                    let (column, row) = (index % gallery.columns, index / gallery.columns);
                    let offset = Vec2::new(column as f32, row as f32) * CELL;
                    Rect::from_min_size(origin + Vec2::new(left.max(0.0), 0.0) + offset, CELL)
                };
                if std::mem::take(&mut gallery.follow_cursor) {
                    ui.scroll_to_rect(place(gallery.cursor), None);
                }
                let first = (viewport.top() / CELL.y) as usize * gallery.columns;
                let end = (viewport.bottom() / CELL.y).ceil() as usize * gallery.columns;
                let visible = first..end.min(folder.len());
                let places: Vec<Rect> = visible.clone().map(place).collect();
                for (index, rect) in visible.zip(places) {
                    let Some(path) = folder.get(index) else {
                        continue;
                    };
                    show_cell(ui, gallery, index, rect, path, thumbnails, commands);
                }
            });
    });
}

fn show_cell(
    ui: &mut Ui,
    gallery: &mut Gallery,
    index: usize,
    rect: Rect,
    path: &Path,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    let response = ui.interact(rect, ui.scope_id().with(index), Sense::click());
    let visuals = ui.visuals();
    let frame = rect.shrink(4.0);
    let is_selected = gallery.selected.contains(&index);
    if is_selected {
        ui.painter()
            .rect_filled(frame, 6.0, visuals.selection.bg_fill);
    } else if response.hovered() {
        let fill = visuals.widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(frame, 6.0, fill);
    }
    if index == gallery.cursor {
        let stroke = visuals.selection.stroke;
        ui.painter()
            .rect_stroke(frame, 6.0, stroke, egui::StrokeKind::Inside);
    }
    let mut picture = frame.shrink(6.0);
    picture.max.y -= NAME_HEIGHT;
    show_thumbnail(ui, thumbnails, path, picture);

    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name_place = Rect::from_min_max(
        egui::pos2(frame.left() + 6.0, picture.max.y),
        frame.max - Vec2::new(6.0, 2.0),
    );
    let label = egui::Label::new(&*name).truncate().selectable(false);
    ui.put(name_place, label);

    if response.clicked() {
        let modifiers = ui.input(|input| input.modifiers);
        if modifiers.command {
            gallery.toggle_selected(index);
        } else if modifiers.shift {
            gallery.select_up_to(index);
        } else {
            commands.push(Command::OpenAt(index));
        }
        gallery.cursor = index;
    }
    response.on_hover_text(name);
}

/// The neighbors of the current image. Scrolls along when it changes.
pub(super) fn show_strip(
    ui: &mut Ui,
    folder: &Folder,
    current: Option<usize>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    egui::Panel::bottom("filmstrip")
        .exact_size(STRIP_HEIGHT)
        .show(ui, |ui| {
            let side = ui.available_height();
            let shown_id = ui.scope_id().with("shown");
            egui::ScrollArea::horizontal()
                .auto_shrink(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show_viewport(ui, |ui, viewport| {
                    ui.set_width(folder.len() as f32 * side);
                    let origin = ui.min_rect().min;
                    let place = |index: usize| {
                        let offset = Vec2::new(index as f32 * side, 0.0);
                        Rect::from_min_size(origin + offset, Vec2::splat(side))
                    };
                    let shown = ui.data(|data| data.get_temp::<Option<usize>>(shown_id));
                    if let Some(current) = current
                        && shown != Some(Some(current))
                    {
                        ui.scroll_to_rect(place(current), Some(Align::Center));
                    }
                    ui.data_mut(|data| data.insert_temp(shown_id, current));

                    let first = (viewport.left() / side).max(0.0) as usize;
                    let end = ((viewport.right() / side).ceil() as usize).min(folder.len());
                    for index in first..end {
                        let Some(path) = folder.get(index) else {
                            continue;
                        };
                        let rect = place(index);
                        let response = ui.interact(rect, ui.scope_id().with(index), Sense::click());
                        show_thumbnail(ui, thumbnails, path, rect.shrink(5.0));
                        if Some(index) == current || response.hovered() {
                            let stroke = if Some(index) == current {
                                egui::Stroke::new(2.0, ui.visuals().selection.stroke.color)
                            } else {
                                ui.visuals().widgets.hovered.bg_stroke
                            };
                            let kind = egui::StrokeKind::Inside;
                            ui.painter()
                                .rect_stroke(rect.shrink(2.0), 5.0, stroke, kind);
                        }
                        if response.clicked() {
                            commands.push(Command::OpenAt(index));
                        }
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        response.on_hover_text(name);
                    }
                });
        });
}

fn show_thumbnail(ui: &Ui, thumbnails: &mut Thumbnails, path: &Path, place: Rect) {
    let color = ui.visuals().weak_text_color();
    match thumbnails.get(ui.ctx(), path) {
        Ok(Some((texture, size))) => {
            let scale = (place.width() / size.x)
                .min(place.height() / size.y)
                .min(1.0);
            let rect = Align2::CENTER_CENTER.align_size_within_rect(size * scale, place);
            let whole = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter().image(texture, rect, whole, Color32::WHITE);
        }
        Ok(None) => {
            let fill = color.gamma_multiply(0.12);
            ui.painter().rect_filled(place.shrink(8.0), 4.0, fill);
        }
        Err(()) => {
            let font = egui::FontId::proportional(26.0);
            let center = Align2::CENTER_CENTER;
            ui.painter()
                .text(place.center(), center, icon::IMAGE_BROKEN, font, color);
        }
    }
}
