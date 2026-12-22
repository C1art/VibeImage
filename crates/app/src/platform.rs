//! Operating system features. Other systems are for development only and get simple stand-ins.

use std::path::{Path, PathBuf};

#[cfg(windows)]
mod system {
    use std::{os::windows::process::CommandExt, process::Command};

    use super::{Path, PathBuf};

    pub fn pick_image() -> Option<PathBuf> {
        let extensions: Vec<&str> = codec::Format::ALL
            .iter()
            .flat_map(|format| format.extensions())
            .copied()
            .collect();
        rfd::FileDialog::new()
            .add_filter("Images", &extensions)
            .add_filter("All files", &["*"])
            .pick_file()
    }

    pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|error| error.to_string())
    }

    pub fn show_in_folder(path: &Path) -> Result<(), String> {
        // Explorer has its own quoting rules, so the usual argument escaping would break paths.
        // Windows file names can't contain quotes.
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Path, PathBuf};

    pub fn pick_image() -> Option<PathBuf> {
        None
    }

    pub fn move_to_recycle_bin(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn show_in_folder(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }
}

pub use system::{move_to_recycle_bin, pick_image, show_in_folder};
