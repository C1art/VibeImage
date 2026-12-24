//! Pieces that the viewer and the editor put together in the same way.

use egui::{Align, Button, Context, Id, Key, Layout, Modal, RichText, Ui, Vec2};
use style::Kind;

use crate::language::tr;

/// How a dialog was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    Alternative,
    Cancel,
}

/// A question that has to be answered before anything else.
pub fn show_modal(
    context: &Context,
    id: &'static str,
    width: f32,
    content: impl FnOnce(&mut Ui, &mut Option<Answer>),
) -> Option<Answer> {
    let mut answer = None;
    let response = Modal::new(Id::unique(id))
        .frame(style::card_frame())
        .show(context, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.0;
            content(ui, &mut answer);
        });
    if response.should_close() {
        answer.get_or_insert(Answer::Cancel);
    }
    answer
}

/// The last row of a dialog.
pub fn answer_buttons(
    ui: &mut Ui,
    confirm: &str,
    alternative: Option<&str>,
    answer: &mut Option<Answer>,
) {
    ui.add_space(4.0);
    row_from_right(ui, |ui| {
        // Enter presses the focused button instead, if there is one.
        let is_free = ui.memory(|memory| memory.focused().is_none());
        let enter = is_free && ui.input(|input| input.key_pressed(Key::Enter));
        if style::button(ui, Kind::Primary, None, confirm).clicked() || enter {
            *answer = Some(Answer::Confirm);
        }
        if let Some(alternative) = alternative
            && style::button(ui, Kind::Secondary, None, alternative).clicked()
        {
            *answer = Some(Answer::Alternative);
        }
        if style::button(ui, Kind::Ghost, None, tr("Cancel")).clicked() {
            *answer = Some(Answer::Cancel);
        }
    });
}

/// For dialogs where there is nothing to confirm.
pub fn single_button(ui: &mut Ui, text: &str, answer: &mut Option<Answer>) {
    row_from_right(ui, |ui| {
        if style::button(ui, Kind::Secondary, None, text).clicked() {
            *answer = Some(Answer::Cancel);
        }
    });
}

/// Doesn't claim more height than it needs, or dialogs whose content shrinks would keep a gap.
fn row_from_right(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), content);
}

/// Explains something in a dialog or panel.
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(12.5).color(style::TEXT_DIM));
}

/// An entry of a menu with its shortcut. Closes the menu when it is chosen.
pub fn menu_entry(ui: &mut Ui, enabled: bool, icon: &str, text: &str, shortcut: &str) -> bool {
    let shortcut = RichText::new(shortcut_text(shortcut)).color(style::TEXT_DIM);
    let button = Button::new(format!("{icon}  {text}"))
        .shortcut_text(shortcut)
        .frame_when_inactive(false)
        .min_size(Vec2::new(ui.available_width(), 28.0));
    let is_chosen = ui.add_enabled(enabled, button).clicked();
    if is_chosen {
        ui.close();
    }
    is_chosen
}

/// Shortcuts with the names that keys have on keyboards of the current language.
pub fn shortcut_text(english: &str) -> String {
    english
        .replace("Ctrl", tr("Ctrl"))
        .replace("Shift", tr("Shift"))
        .replace("Del", tr("Del"))
        .replace("Space", tr("Space"))
}
