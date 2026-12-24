//! The settings window. Every change counts right away.

use egui::{Align2, ComboBox, Context, Id, RichText, Ui, Vec2};
use library::{LanguageChoice, Settings, WheelAction};
use style::{ColorTheme, Kind, section_title};

use super::parts::hint;
use crate::command::Command;
use crate::language::tr;

const WIDTH: f32 = 400.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    General,
    Viewer,
}

/// What the window shows besides the settings themselves.
#[derive(Clone, Copy, Debug)]
pub struct UpdateCheck<'a> {
    pub is_running: bool,
    /// How the last check that the user asked for went.
    pub result: Option<&'a str>,
}

pub(super) fn show(
    context: &Context,
    is_open: &mut bool,
    settings: &mut Settings,
    check: UpdateCheck<'_>,
    commands: &mut Vec<Command>,
) {
    let tab_id = Id::unique("settings tab");
    let mut tab: Tab = context
        .data(|data| data.get_temp(tab_id))
        .unwrap_or_default();
    style::window(tr("Settings"))
        .id(Id::unique("settings"))
        .open(is_open)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(context, |ui| {
            ui.set_width(WIDTH);
            const TABS: [Tab; 2] = [Tab::General, Tab::Viewer];
            let open = TABS.iter().position(|other| *other == tab).unwrap_or(0);
            if let Some(index) = style::tabs(ui, &[tr("General"), tr("Viewer")], open) {
                tab = TABS[index];
            }
            ui.add_space(8.0);
            // Equally high, or the window would jump when switching.
            ui.vertical(|ui| {
                ui.set_min_height(320.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                match tab {
                    Tab::General => show_general(ui, settings, check, commands),
                    Tab::Viewer => show_viewer(ui, settings),
                }
            });
            ui.separator();
            show_about(ui, commands);
        });
    context.data_mut(|data| data.insert_temp(tab_id, tab));
}

fn show_general(
    ui: &mut Ui,
    settings: &mut Settings,
    check: UpdateCheck<'_>,
    commands: &mut Vec<Command>,
) {
    section_title(ui, tr("Color"));
    style::color_swatches(ui, &mut settings.accent, color_name);
    ui.add_space(6.0);
    section_title(ui, tr("Language"));
    ComboBox::from_id_salt("language")
        .selected_text(language_name(settings.language))
        .width(180.0)
        .show_ui(ui, |ui| {
            for language in LanguageChoice::ALL {
                let name = language_name(language);
                ui.selectable_value(&mut settings.language, language, name);
            }
        });
    ui.add_space(6.0);
    section_title(ui, tr("Window"));
    let one = tr("Open every file in the same window");
    style::toggle(ui, &mut settings.single_window, one)
        .on_hover_text(tr("Otherwise, every file gets a window of its own"));
    ui.add_space(6.0);
    section_title(ui, tr("Updates"));
    let automatically = tr("Look for them when the app starts");
    style::toggle(ui, &mut settings.check_for_updates, automatically);
    ui.horizontal(|ui| {
        let now = tr("Check now");
        if style::button_enabled(ui, Kind::Secondary, None, now, !check.is_running).clicked() {
            commands.push(Command::CheckForUpdates);
        }
        if settings.skipped_version.is_some()
            && style::button(ui, Kind::Ghost, None, tr("Stop skipping"))
                .on_hover_text(tr("Offers the version again that you skipped"))
                .clicked()
        {
            settings.skipped_version = None;
        }
    });
    if check.is_running {
        hint(ui, tr("Checking…"));
    } else if let Some(result) = check.result {
        hint(ui, result);
    }
}

fn show_viewer(ui: &mut Ui, settings: &mut Settings) {
    section_title(ui, tr("Controls"));
    let fade = tr("Hide the controls while the mouse rests");
    style::toggle(ui, &mut settings.fading_controls, fade).on_hover_text(tr(
        "The image then fills the whole window, and the controls lie on it",
    ));
    let strip = tr("Show a filmstrip below the image");
    style::toggle(ui, &mut settings.filmstrip, strip);
    ui.add_space(6.0);
    section_title(ui, tr("Zooming in"));
    let smooth = tr("Smooth out the pixels");
    style::toggle(ui, &mut settings.smooth_zoom, smooth)
        .on_hover_text(tr("Off shows every pixel as a square, as the editor does"));
    ui.add_space(6.0);
    section_title(ui, tr("Mouse wheel"));
    let choices = [WheelAction::Zoom, WheelAction::Browse];
    let picked = choices.iter().position(|action| *action == settings.wheel);
    if let Some(index) = style::chips(ui, &[tr("Zoom"), tr("Next image")], picked) {
        settings.wheel = choices[index];
    }
    hint(ui, tr("Hold Ctrl for the other one"));
}

fn show_about(ui: &mut Ui, commands: &mut Vec<Command>) {
    ui.horizontal(|ui| {
        let version = concat!("VibeImage ", env!("CARGO_PKG_VERSION"), "  ·  MIT  ·");
        ui.label(RichText::new(version).color(style::TEXT_DIM));
        if ui.link(tr("Releases")).clicked() {
            commands.push(Command::ShowReleases);
        }
    });
}

fn color_name(theme: ColorTheme) -> &'static str {
    match theme {
        ColorTheme::Teal => tr("Teal"),
        ColorTheme::Ocean => tr("Ocean"),
        ColorTheme::Mint => tr("Mint"),
        ColorTheme::Amber => tr("Amber"),
        ColorTheme::Coral => tr("Coral"),
        ColorTheme::Purple => tr("Purple"),
        ColorTheme::Graphite => tr("Graphite"),
    }
}

fn language_name(language: LanguageChoice) -> &'static str {
    match language {
        LanguageChoice::System => "Windows",
        LanguageChoice::English => "English",
        LanguageChoice::German => "Deutsch",
        LanguageChoice::Spanish => "Español",
        LanguageChoice::French => "Français",
    }
}
