use egui::{TextureHandle, Ui};
use egui_phosphor::regular as icon;
use style::{ColorTheme, Icon, Recent, Welcome, WelcomeAnswer};

use super::Status;
use crate::language::tr;
use crate::{command::Command, files, thumbnails::Thumbnails};

const LOGO_SIDE: usize = 64;

fn logo(theme: ColorTheme) -> &'static [u8] {
    match theme {
        ColorTheme::Teal => include_bytes!("../../assets/icons/teal-64.rgba"),
        ColorTheme::Ocean => include_bytes!("../../assets/icons/ocean-64.rgba"),
        ColorTheme::Mint => include_bytes!("../../assets/icons/mint-64.rgba"),
        ColorTheme::Amber => include_bytes!("../../assets/icons/amber-64.rgba"),
        ColorTheme::Coral => include_bytes!("../../assets/icons/coral-64.rgba"),
        ColorTheme::Purple => include_bytes!("../../assets/icons/purple-64.rgba"),
        ColorTheme::Graphite => include_bytes!("../../assets/icons/graphite-64.rgba"),
    }
}

fn logo_texture(ui: &Ui, theme: ColorTheme) -> TextureHandle {
    let id = egui::Id::unique(("logo", theme.id()));
    if let Some(texture) = ui.data(|data| data.get_temp::<TextureHandle>(id)) {
        return texture;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([LOGO_SIDE; 2], logo(theme));
    let texture = ui
        .ctx()
        .load_texture("logo", image, egui::TextureOptions::LINEAR);
    ui.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

pub(super) fn show(
    ui: &mut Ui,
    status: &Status<'_>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    let recent: Vec<Recent<'_>> = status
        .recent
        .iter()
        .map(|path| {
            let is_project = files::is_project(path);
            let picture = if is_project {
                None
            } else {
                thumbnails.get(ui.ctx(), path).ok().flatten()
            };
            let text = |text: Option<&std::ffi::OsStr>| {
                text.unwrap_or_default().to_string_lossy().into_owned()
            };
            Recent {
                name: text(path.file_name()),
                folder: text(path.parent().map(AsRef::as_ref)),
                picture,
                icon: Icon::Glyph(if is_project { icon::STACK } else { icon::IMAGE }),
            }
        })
        .collect();
    let answer = style::welcome(
        ui,
        &Welcome {
            logo: logo_texture(ui, status.accent).id(),
            name: "VibeImage",
            hint: tr("Drop an image here, or open one to start."),
            open: tr("Open file"),
            open_icon: Icon::Glyph(icon::FOLDER_OPEN),
            others: &[(tr("New canvas"), Icon::Glyph(icon::FILE_PLUS))],
            shortcuts: &format!("{}  F1", tr("Shortcuts")),
            settings: tr("Settings (Ctrl+,)"),
            settings_icon: Icon::Glyph(icon::GEAR_SIX),
            error: status.error,
            recent_title: tr("Recent"),
            clear: tr("Clear history"),
            recent: &recent,
        },
    );
    commands.extend(answer.map(|answer| match answer {
        WelcomeAnswer::Open => Command::Open,
        WelcomeAnswer::Other(_) => Command::NewCanvas,
        WelcomeAnswer::OpenRecent(index) => Command::OpenRecent(index),
        WelcomeAnswer::ClearRecent => Command::ClearRecent,
        WelcomeAnswer::Shortcuts => Command::ToggleShortcuts,
        WelcomeAnswer::Settings => Command::ToggleSettings,
    }));
}
