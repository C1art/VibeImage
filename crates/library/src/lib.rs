//! Settings and recent files.

mod error;
mod recent;
mod settings;
mod store;

pub use error::LibraryError;
pub use recent::RecentFiles;
pub use settings::{BackgroundRemoval, EditorSettings, LanguageChoice, Settings, WheelAction};
pub use store::{Library, WindowPlacement, data_folder, models_folder};
