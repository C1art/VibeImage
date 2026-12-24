use serde::{Deserialize, Serialize};
use style::ColorTheme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageChoice {
    #[default]
    System,
    English,
    German,
    Spanish,
    French,
}

impl LanguageChoice {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::English,
        Self::German,
        Self::Spanish,
        Self::French,
    ];
}

/// What the mouse wheel does over an image; Ctrl switches to the other action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WheelAction {
    #[default]
    Zoom,
    Browse,
}

/// What the editor's tools were last set to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Red, green, blue and opacity.
    pub color: [u8; 4],
    /// Newest first.
    pub recent_colors: Vec<[u8; 4]>,
    /// In pixels.
    pub brush_size: u16,
    /// In percent.
    pub brush_hardness: u8,
    /// In percent.
    pub brush_opacity: u8,
    /// Line thickness of shapes in pixels.
    pub thickness: u16,
    pub font: String,
    pub snapping: bool,
    /// File extension of the last export.
    pub export_format: String,
    pub export_quality: u8,
    pub background_removal: BackgroundRemoval,
}

/// How the editor finds the background of an image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundRemoval {
    /// With a large AI model.
    #[default]
    Best,
    /// With a small AI model.
    Fast,
    /// By the colors at the edges.
    Plain,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            color: [230, 60, 50, 255],
            recent_colors: Vec::new(),
            brush_size: 24,
            brush_hardness: 80,
            brush_opacity: 100,
            thickness: 6,
            font: String::new(),
            snapping: true,
            export_format: "png".into(),
            export_quality: 92,
            background_removal: BackgroundRemoval::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Older versions had a `theme` with other values.
    pub accent: ColorTheme,
    pub language: LanguageChoice,
    pub wheel: WheelAction,
    pub check_for_updates: bool,
    /// An update that shouldn't be offered again.
    pub skipped_version: Option<String>,
    pub filmstrip: bool,
    /// Whether the viewer blends the pixels of an enlarged image instead of showing squares.
    pub smooth_zoom: bool,
    /// Whether the controls lie on the image and disappear while the mouse rests.
    pub fading_controls: bool,
    /// Whether files open in the window that is already there.
    pub single_window: bool,
    pub editor: EditorSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            accent: ColorTheme::Purple,
            language: LanguageChoice::default(),
            wheel: WheelAction::default(),
            check_for_updates: true,
            skipped_version: None,
            filmstrip: false,
            smooth_zoom: true,
            fading_controls: false,
            single_window: false,
            editor: EditorSettings::default(),
        }
    }
}

impl Settings {
    /// Takes over what is different between two versions, and leaves everything else as it is.
    /// Other windows may have changed other settings in the meantime.
    pub fn adopt_changes(&mut self, before: &Self, after: &Self) {
        macro_rules! adopt {
            ($($field:ident),+) => {{
                // Doesn't compile if a field is missing.
                let Self { $($field: _),+ } = before;
                $(if before.$field != after.$field {
                    self.$field = after.$field.clone();
                })+
            }};
        }
        adopt!(
            accent,
            language,
            wheel,
            check_for_updates,
            skipped_version,
            filmstrip,
            smooth_zoom,
            fading_controls,
            single_window,
            editor
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_of_other_windows_are_kept() {
        let before = Settings::default();
        let after = Settings {
            filmstrip: true,
            ..before.clone()
        };
        let mut stored = Settings {
            accent: ColorTheme::Mint,
            ..before.clone()
        };
        stored.adopt_changes(&before, &after);
        assert!(stored.filmstrip);
        assert_eq!(stored.accent, ColorTheme::Mint);
    }
}
