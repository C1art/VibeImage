use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub language: LanguageChoice,
    pub wheel: WheelAction,
    pub check_for_updates: bool,
    pub filmstrip: bool,
    pub editor: EditorSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            language: LanguageChoice::default(),
            wheel: WheelAction::default(),
            check_for_updates: true,
            filmstrip: false,
            editor: EditorSettings::default(),
        }
    }
}
