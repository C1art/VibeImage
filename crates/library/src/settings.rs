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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub language: LanguageChoice,
    pub wheel: WheelAction,
    pub check_for_updates: bool,
    pub filmstrip: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            language: LanguageChoice::default(),
            wheel: WheelAction::default(),
            check_for_updates: true,
            filmstrip: false,
        }
    }
}
