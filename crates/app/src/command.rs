use winit::{
    event::KeyEvent,
    keyboard::{Key, ModifiersState, NamedKey},
};

/// Something the user can ask for with a key or a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    /// Opens an entry of the recent files list.
    OpenRecent(usize),
    ClearRecent,
    /// Opens an image of the folder by its position.
    OpenAt(usize),
    ToggleGallery,
    ToggleFilmstrip,
    ToggleSlideshow,
    /// Converts or resizes images.
    Convert,
    CancelConversion,
    Print,
    /// Opens the current image in the editor.
    Edit,
    /// The same, to remove its background right away.
    RemoveBackground,
    NewCanvas,
    /// Goes back to the welcome screen.
    CloseFile,
    ToggleSettings,
    ToggleShortcuts,
    CheckForUpdates,
    InstallUpdate,
    PostponeUpdate,
    /// Never offers this version again.
    SkipUpdate,
    CancelUpdate,
    ShowReleases,
    SaveOrientation,
    CopyImage,
    CopyPath,
    Paste,
    Rename,
    Delete,
    ShowInFolder,
    ConfirmDialog,
    CancelDialog,
    Next,
    Previous,
    ZoomIn,
    ZoomOut,
    Fit,
    ActualSize,
    RotateClockwise,
    RotateCounterclockwise,
    FlipHorizontally,
    FlipVertically,
    ToggleFullscreen,
    LeaveFullscreen,
    ToggleInfo,
    TogglePlayback,
}

impl Command {
    /// Keys that work everywhere in the app.
    pub fn from_global_key(event: &KeyEvent, modifiers: ModifiersState) -> Option<Self> {
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::F1) => Some(Self::ToggleShortcuts),
            Key::Character(",") if modifiers.control_key() => Some(Self::ToggleSettings),
            _ => None,
        }
    }

    pub fn from_key(event: &KeyEvent, modifiers: ModifiersState) -> Option<Self> {
        if modifiers.alt_key() || modifiers.super_key() {
            return None;
        }
        // Caps Lock changes the letters too, so only the Shift key itself counts.
        let shift = modifiers.shift_key();
        let logical_key = match &event.logical_key {
            Key::Character(text) => Key::Character(text.to_lowercase().into()),
            key => key.clone(),
        };
        if modifiers.control_key() {
            return match logical_key.as_ref() {
                Key::Character("+" | "=") => Some(Self::ZoomIn),
                Key::Character("-") => Some(Self::ZoomOut),
                Key::Character("0") => Some(Self::Fit),
                Key::Character("1") => Some(Self::ActualSize),
                Key::Character("w") => Some(Self::CloseFile),
                Key::Character("o") => Some(Self::Open),
                Key::Character("n") => Some(Self::NewCanvas),
                Key::Character("s") => Some(Self::SaveOrientation),
                Key::Character("c") if shift => Some(Self::CopyPath),
                Key::Character("c") => Some(Self::CopyImage),
                Key::Character("v") => Some(Self::Paste),
                Key::Character("p") => Some(Self::Print),
                Key::Character("e") => Some(Self::ShowInFolder),
                _ => None,
            };
        }
        let command = match logical_key.as_ref() {
            Key::Named(NamedKey::ArrowRight | NamedKey::PageDown) => Self::Next,
            Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp) => Self::Previous,
            Key::Named(NamedKey::Space) => Self::TogglePlayback,
            Key::Named(NamedKey::Tab) => Self::ToggleInfo,
            Key::Named(NamedKey::F2) => Self::Rename,
            Key::Named(NamedKey::Delete) => Self::Delete,
            Key::Named(NamedKey::F11) => Self::ToggleFullscreen,
            Key::Named(NamedKey::F5) => Self::ToggleSlideshow,
            Key::Named(NamedKey::Escape) => Self::LeaveFullscreen,
            Key::Character("+" | "=") => Self::ZoomIn,
            Key::Character("-") => Self::ZoomOut,
            Key::Character("0") => Self::Fit,
            Key::Character("1") => Self::ActualSize,
            Key::Character("r") if shift => Self::RotateCounterclockwise,
            Key::Character("r") => Self::RotateClockwise,
            Key::Character("h") => Self::FlipHorizontally,
            Key::Character("v") => Self::FlipVertically,
            Key::Character("e") => Self::Edit,
            Key::Character("b") => Self::RemoveBackground,
            Key::Character("f") => Self::ToggleFullscreen,
            Key::Character("g") => Self::ToggleGallery,
            Key::Character("t") => Self::ToggleFilmstrip,
            Key::Character("i") => Self::ToggleInfo,
            _ => return None,
        };
        Some(command)
    }
}
