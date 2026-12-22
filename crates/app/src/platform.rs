//! Operating system features. Other systems are for development only and get simple stand-ins.

use std::path::{Path, PathBuf};

use winit::window::WindowAttributes;

#[cfg(windows)]
mod system {
    use std::{os::windows::process::CommandExt, process::Command};

    use winit::{
        dpi::PhysicalSize,
        platform::windows::{IconExtWindows, WindowAttributesExtWindows},
        window::Icon,
    };

    use super::{Path, PathBuf, WindowAttributes};

    pub fn pick_image() -> Option<PathBuf> {
        let mut extensions: Vec<&str> = codec::Format::ALL
            .iter()
            .flat_map(|format| format.extensions())
            .copied()
            .collect();
        extensions.push(document::PROJECT_EXTENSION);
        rfd::FileDialog::new()
            .add_filter("Images", &extensions)
            .add_filter("All files", &["*"])
            .pick_file()
    }

    pub fn choose_save_path(name: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .add_filter(kind, extensions)
            .set_file_name(name)
            .save_file()
    }

    /// Shows the program's own icon in the title bar and the taskbar.
    pub fn with_icon(attributes: WindowAttributes) -> WindowAttributes {
        // The number is the one that build.rs gives the icon.
        let icon = |size| Icon::from_resource(1, Some(PhysicalSize::new(size, size))).ok();
        attributes
            .with_window_icon(icon(32))
            .with_taskbar_icon(icon(64))
    }

    pub fn run_installer(path: &Path) -> Result<(), String> {
        Command::new(path)
            .arg("/SILENT")
            .spawn()
            .map(drop)
            .map_err(|error| error.to_string())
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
    use super::{Path, PathBuf, WindowAttributes};

    /// Answers every file dialog, because there are none here.
    const DIALOG_ANSWER: &str = "VIBEIMAGE_DIALOG_PATH";

    pub fn pick_image() -> Option<PathBuf> {
        std::env::var_os(DIALOG_ANSWER).map(PathBuf::from)
    }

    pub fn choose_save_path(name: &str, _: &str, _: &[&str]) -> Option<PathBuf> {
        pick_image().map(|path| path.with_file_name(name))
    }

    pub fn with_icon(attributes: WindowAttributes) -> WindowAttributes {
        attributes
    }

    pub fn run_installer(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn move_to_recycle_bin(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn show_in_folder(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }
}

pub use system::{
    choose_save_path, move_to_recycle_bin, pick_image, run_installer, show_in_folder, with_icon,
};
