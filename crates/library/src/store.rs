use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{LibraryError, RecentFiles, Settings};

const FILE_NAME: &str = "library.json";
const CURRENT_VERSION: u32 = 1;

/// Everything the app remembers between runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    version: u32,
    pub settings: Settings,
    pub recent: RecentFiles,
    pub window: Option<WindowPlacement>,
}

/// Where the window was when it was closed last, in pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    /// Without the borders. Also remembered while it is maximized.
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            settings: Settings::default(),
            recent: RecentFiles::default(),
            window: None,
        }
    }
}

/// `%APPDATA%\VibeImage` on Windows.
pub fn data_folder() -> Result<PathBuf, LibraryError> {
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))
    };
    base.map(|base| base.join("VibeImage"))
        .ok_or(LibraryError::NoDataFolder)
}

/// For large files that can be downloaded again, so they shouldn't follow the user to other PCs:
/// `%LOCALAPPDATA%\VibeImage\models` on Windows.
pub fn models_folder() -> Result<PathBuf, LibraryError> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/share")))
    };
    base.map(|base| base.join("VibeImage").join("models"))
        .ok_or(LibraryError::NoDataFolder)
}

impl Library {
    /// Starts fresh when nothing was saved yet.
    pub fn load(folder: &Path) -> Result<Self, LibraryError> {
        let path = folder.join(FILE_NAME);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        match serde_json::from_str(&text) {
            Ok(library) => Ok(library),
            Err(error) => {
                // Keep the unreadable file, since the next save would replace it.
                fs::rename(&path, path.with_extension("json.bad"))?;
                Err(error.into())
            }
        }
    }

    pub fn save(&self, folder: &Path) -> Result<(), LibraryError> {
        fs::create_dir_all(folder)?;
        let path = folder.join(FILE_NAME);
        let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        fs::rename(&temporary, &path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WheelAction;
    use style::ColorTheme;

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let folder =
                env::temp_dir().join(format!("vibeimage-library-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn library_round_trips() {
        let folder = TempFolder::new("round-trip");
        let mut library = Library::default();
        library.settings.accent = ColorTheme::Coral;
        library.recent.add(Path::new("a.png"));
        library.recent.add(Path::new("b.png"));
        library.recent.add(Path::new("a.png"));
        library.save(&folder.0).unwrap();
        let loaded = Library::load(&folder.0).unwrap();
        assert_eq!(loaded, library);
        assert_eq!(
            loaded.recent.iter().collect::<Vec<_>>(),
            [Path::new("a.png"), Path::new("b.png")]
        );
    }

    #[test]
    fn files_of_other_versions_still_load() {
        let folder = TempFolder::new("partial");
        let text =
            r#"{"version": 1, "settings": {"theme": "light", "wheel": "browse", "future": 3}}"#;
        fs::write(folder.0.join(FILE_NAME), text).unwrap();
        let library = Library::load(&folder.0).unwrap();
        assert_eq!(library.settings.wheel, WheelAction::Browse);
        assert_eq!(library.settings.accent, ColorTheme::Purple);
        assert!(library.settings.check_for_updates);
    }

    #[test]
    fn unreadable_file_is_kept_aside() {
        let folder = TempFolder::new("broken");
        fs::write(folder.0.join(FILE_NAME), "{ broken").unwrap();
        assert!(Library::load(&folder.0).is_err());
        assert!(folder.0.join("library.json.bad").exists());
        assert_eq!(Library::load(&folder.0).unwrap(), Library::default());
    }
}
