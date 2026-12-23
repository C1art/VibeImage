//! Settings and recent files.

mod error;
mod recent;
mod settings;
mod store;

pub use error::LibraryError;
pub use recent::RecentFiles;
pub use settings::{LanguageChoice, Settings, ThemeChoice, WheelAction};
pub use store::{Library, data_folder};
