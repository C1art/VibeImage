//! The bars around the image: the file at the top, and what can be done with it at the bottom.

use std::time::{Duration, Instant};

use egui::{
    Align, Area, Color32, CursorIcon, Frame, Id, Label, Layout, Margin, Order, Panel, Popup, Rect,
    RichText, Ui, UiBuilder, Vec2, pos2,
};
use egui_phosphor::regular as icon;
use style::Kind;

use super::{ImageStatus, STRIP_HEIGHT, Status, gallery, parts::menu_entry};
use crate::language::tr;
use crate::{command::Command, thumbnails::Thumbnails};

/// Heights in logical points.
pub const TOP_HEIGHT: f32 = 48.0;
pub const BOTTOM_HEIGHT: f32 = 56.0;

const BUTTON: f32 = 34.0;
/// From this width on, there is space for the less important buttons.
const WIDE: f32 = 760.0;
const FADE_SECONDS: f32 = 0.18;
/// How long the controls stay after the mouse was moved.
pub const REST: Duration = Duration::from_millis(2200);

/// How the controls share the window with the image.
#[derive(Clone, Copy, Debug)]
pub enum Controls {
    /// The image gets the space between them.
    Docked,
    /// They lie on the image, and disappear once the mouse has rested.
    Floating { until: Instant },
}

pub(super) fn show(
    ui: &mut Ui,
    status: &Status<'_>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    match status.controls {
        Controls::Docked => {
            let frame = Frame::new()
                .fill(style::BACKGROUND)
                .inner_margin(Margin::symmetric(12, 0));
            Panel::top("file bar")
                .exact_size(TOP_HEIGHT)
                .frame(frame)
                .show_separator_line(false)
                .show(ui, |ui| in_row(ui, |ui| show_top(ui, status, commands)));
            Panel::bottom("control bar")
                .exact_size(BOTTOM_HEIGHT)
                .frame(frame)
                .show_separator_line(false)
                .show(ui, |ui| in_row(ui, |ui| show_bottom(ui, status, commands)));
            if status.has_strip {
                Panel::bottom("filmstrip")
                    .exact_size(STRIP_HEIGHT)
                    .frame(frame)
                    .show_separator_line(false)
                    .show(ui, |ui| show_strip(ui, status, thumbnails, commands));
            }
        }
        Controls::Floating { until } => {
            show_floating(ui, until, status, thumbnails, commands);
        }
    }
}

fn show_floating(
    ui: &mut Ui,
    until: Instant,
    status: &Status<'_>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    let context = &ui.ctx().clone();
    let window = context.content_rect();
    let strip = if status.has_strip { STRIP_HEIGHT } else { 0.0 };
    let top = Rect::from_min_max(
        window.min,
        pos2(window.right(), window.top() + TOP_HEIGHT + 24.0),
    );
    let bottom = Rect::from_min_max(
        pos2(
            window.left(),
            window.bottom() - BOTTOM_HEIGHT - strip - 32.0,
        ),
        window.max,
    );
    let rest = until.saturating_duration_since(Instant::now());
    if !rest.is_zero() {
        context.request_repaint_after(rest);
    }
    let is_near = context.pointer_hover_pos().is_some_and(|pointer| {
        pointer.y < window.top() + TOP_HEIGHT || pointer.y > window.bottom() - BOTTOM_HEIGHT - strip
    });
    let is_visible = !rest.is_zero() || is_near || Popup::is_any_open(context);
    let id = Id::unique("floating controls");
    let opacity = context.animate_bool_with_time(id, is_visible, FADE_SECONDS);
    if opacity == 0.0 {
        if !context.is_pointer_over_egui() {
            context.set_cursor_icon(CursorIcon::None);
        }
        return;
    }
    // Below the areas, and without keeping the mouse from the image.
    ui.scope(|ui| {
        ui.set_opacity(opacity);
        let shade = Color32::from_black_alpha(200);
        style::vertical_fade(ui, top, shade, Color32::TRANSPARENT);
        style::vertical_fade(ui, bottom, Color32::TRANSPARENT, shade);
    });
    let area = |name: &'static str, rect: Rect, content: &mut dyn FnMut(&mut Ui)| {
        Area::new(Id::unique(name))
            .fixed_pos(rect.min)
            .constrain(false)
            .fade_in(false)
            .order(Order::Middle)
            .show(context, |ui| {
                ui.set_opacity(opacity);
                ui.set_min_size(rect.size());
                in_rect(ui, rect, content);
            });
    };
    let bar = top.with_max_y(top.top() + TOP_HEIGHT);
    area("floating file bar", bar, &mut |ui| {
        in_row(ui, |ui| show_top(ui, status, commands));
    });
    let bar = bottom.with_min_y(bottom.bottom() - BOTTOM_HEIGHT);
    area("floating control bar", bar, &mut |ui| {
        in_row(ui, |ui| show_bottom(ui, status, commands));
    });
    if status.has_strip {
        let corner = pos2(bar.left(), bar.top() - STRIP_HEIGHT);
        let place = Rect::from_min_max(corner, bar.right_top());
        area("floating filmstrip", place, &mut |ui| {
            show_strip(ui, status, thumbnails, commands);
        });
    }
}

fn in_rect(ui: &mut Ui, rect: Rect, content: impl FnOnce(&mut Ui)) {
    let builder = UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 0.0)));
    ui.scope_builder(builder, content);
}

fn in_row(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        content(ui);
    });
}

fn show_strip(
    ui: &mut Ui,
    status: &Status<'_>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    let current = status.image.as_ref().and_then(|image| image.place);
    let current = current.map(|(position, _)| position - 1);
    gallery::show_strip(ui, status.folder, current, thumbnails, commands);
}

fn show_top(ui: &mut Ui, status: &Status<'_>, commands: &mut Vec<Command>) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        button(
            ui,
            commands,
            icon::X,
            tr("Close the file (Ctrl+W)"),
            Command::CloseFile,
        );
        let settings = tr("Settings (Ctrl+,)");
        button(
            ui,
            commands,
            icon::GEAR_SIX,
            settings,
            Command::ToggleSettings,
        );
        if let Some(image) = &status.image {
            let info = tr("Image details (Tab)");
            button(ui, commands, icon::INFO, info, Command::ToggleInfo);
            let open = tr("Open (Ctrl+O)");
            button(ui, commands, icon::FOLDER_OPEN, open, Command::Open);
            show_menu(ui, image, status, commands);
        } else {
            let open = tr("Open (Ctrl+O)");
            button(ui, commands, icon::FOLDER_OPEN, open, Command::Open);
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(8.0);
            let name = RichText::new(&status.name).size(14.5).strong();
            ui.add(Label::new(name).truncate().selectable(false));
        });
    });
}

fn show_bottom(ui: &mut Ui, status: &Status<'_>, commands: &mut Vec<Command>) {
    let is_wide = ui.available_width() >= WIDE;
    if status.folder.len() > 1 || status.image.is_none() {
        let previous = tr("Previous (Left)");
        button(ui, commands, icon::CARET_LEFT, previous, Command::Previous);
        button(
            ui,
            commands,
            icon::CARET_RIGHT,
            tr("Next (Right)"),
            Command::Next,
        );
    }
    if let Some(image) = &status.image {
        if let Some((position, count)) = image.place.filter(|(_, count)| *count > 1) {
            let place = RichText::new(format!("{position} / {count}")).size(13.5);
            ui.add(Label::new(place).selectable(false));
            style::separator(ui);
        }
        if let Some(paused) = image.paused {
            let (icon, hint) = if paused {
                (icon::PLAY, tr("Play (Space)"))
            } else {
                (icon::PAUSE, tr("Pause (Space)"))
            };
            button(ui, commands, icon, hint, Command::TogglePlayback);
        }
        let left = tr("Rotate left (Shift+R)");
        let counterclockwise = Command::RotateCounterclockwise;
        button(
            ui,
            commands,
            icon::ARROW_COUNTER_CLOCKWISE,
            left,
            counterclockwise,
        );
        let right = tr("Rotate right (R)");
        button(
            ui,
            commands,
            icon::ARROW_CLOCKWISE,
            right,
            Command::RotateClockwise,
        );
        if is_wide {
            let hint = tr("Flip horizontally (H)");
            button(
                ui,
                commands,
                icon::FLIP_HORIZONTAL,
                hint,
                Command::FlipHorizontally,
            );
            let hint = tr("Flip vertically (V)");
            button(
                ui,
                commands,
                icon::FLIP_VERTICAL,
                hint,
                Command::FlipVertically,
            );
        }
        if image.is_file && image.is_reoriented {
            ui.add_space(4.0);
            let save = tr("Save rotation");
            if style::button(ui, Kind::Primary, None, save)
                .on_hover_text(tr("Save to the file (Ctrl+S)"))
                .clicked()
            {
                commands.push(Command::SaveOrientation);
            }
        }
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        show_bottom_right(ui, status, is_wide, commands);
    });
}

/// Laid out from right to left.
fn show_bottom_right(ui: &mut Ui, status: &Status<'_>, is_wide: bool, commands: &mut Vec<Command>) {
    let (icon, hint) = if status.is_fullscreen {
        (icon::CORNERS_IN, tr("Leave fullscreen (F)"))
    } else {
        (icon::CORNERS_OUT, tr("Fullscreen (F)"))
    };
    button(ui, commands, icon, hint, Command::ToggleFullscreen);
    if status.folder.len() > 1 {
        let all = tr("All images in the folder (G)");
        button(
            ui,
            commands,
            icon::SQUARES_FOUR,
            all,
            Command::ToggleGallery,
        );
        if is_wide {
            let strip = tr("Filmstrip (T)");
            button(
                ui,
                commands,
                icon::FILM_STRIP,
                strip,
                Command::ToggleFilmstrip,
            );
        }
    }
    let Some(image) = &status.image else { return };
    let edit = tr("Open in the editor (E)");
    button(ui, commands, icon::PENCIL_SIMPLE, edit, Command::Edit);
    style::separator(ui);
    if is_wide {
        button(ui, commands, icon::PLUS, tr("Zoom in (+)"), Command::ZoomIn);
    }
    let zoom = format!("{:.0}%", image.zoom * 100.0);
    let hint = tr("Switch between fit (0) and 100% (1)");
    let toggles_to = if image.is_fit {
        Command::ActualSize
    } else {
        Command::Fit
    };
    if style::pill_button(ui, &zoom, 58.0, hint).clicked() {
        commands.push(toggles_to);
    }
    if is_wide && style::icon_button(ui, icon::MINUS, BUTTON, tr("Zoom out (-)")).clicked() {
        commands.push(Command::ZoomOut);
    }
}

fn show_menu(
    ui: &mut Ui,
    image: &ImageStatus<'_>,
    status: &Status<'_>,
    commands: &mut Vec<Command>,
) {
    let button = style::icon_button(ui, icon::DOTS_THREE, BUTTON, tr("More"));
    Popup::menu(&button).show(|ui| {
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let is_file = image.is_file;
        let mut entry = |ui: &mut Ui, enabled, icon: &str, text: &str, keys: &str, command| {
            if menu_entry(ui, enabled, icon, text, keys) {
                commands.push(command);
            }
        };
        let copy = tr("Copy image");
        entry(ui, is_file, icon::COPY, copy, "Ctrl+C", Command::CopyImage);
        let path = tr("Copy path");
        let command = Command::CopyPath;
        entry(ui, is_file, icon::LINK, path, "Ctrl+Shift+C", command);
        let paste = tr("Paste image");
        entry(ui, true, icon::CLIPBOARD, paste, "Ctrl+V", Command::Paste);
        let new = tr("New canvas");
        entry(ui, true, icon::FILE_PLUS, new, "Ctrl+N", Command::NewCanvas);
        ui.separator();
        let explorer = tr("Show in Explorer");
        let command = Command::ShowInFolder;
        entry(ui, is_file, icon::FOLDER, explorer, "Ctrl+E", command);
        let remove = tr("Remove background…");
        let command = Command::RemoveBackground;
        entry(ui, true, icon::USER_FOCUS, remove, "B", command);
        let convert = tr("Convert or resize");
        entry(ui, is_file, icon::SWAP, convert, "", Command::Convert);
        let print = tr("Print");
        entry(ui, is_file, icon::PRINTER, print, "Ctrl+P", Command::Print);
        ui.separator();
        let several = status.folder.len() > 1;
        let strip = tr("Filmstrip");
        let command = Command::ToggleFilmstrip;
        entry(ui, several, icon::FILM_STRIP, strip, "T", command);
        let slideshow = tr("Slideshow");
        let command = Command::ToggleSlideshow;
        entry(ui, several, icon::PRESENTATION, slideshow, "F5", command);
        let horizontally = tr("Flip horizontally");
        let command = Command::FlipHorizontally;
        entry(ui, true, icon::FLIP_HORIZONTAL, horizontally, "H", command);
        let vertically = tr("Flip vertically");
        let command = Command::FlipVertically;
        entry(ui, true, icon::FLIP_VERTICAL, vertically, "V", command);
        ui.separator();
        let rename = tr("Rename");
        entry(ui, is_file, icon::TEXTBOX, rename, "F2", Command::Rename);
        let delete = tr("Delete");
        entry(ui, is_file, icon::TRASH, delete, "Del", Command::Delete);
        ui.separator();
        let shortcuts = tr("Shortcuts");
        let command = Command::ToggleShortcuts;
        entry(ui, true, icon::KEYBOARD, shortcuts, "F1", command);
    });
}

fn button(ui: &mut Ui, commands: &mut Vec<Command>, icon: &str, hint: &str, command: Command) {
    if style::icon_button(ui, icon, BUTTON, hint).clicked() {
        commands.push(command);
    }
}
