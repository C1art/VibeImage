//! Operating system features. Other systems are for development only and get simple stand-ins.

use std::path::{Path, PathBuf};

use winit::window::{Window, WindowAttributes};

#[cfg(windows)]
mod system {
    use std::{
        num::NonZeroIsize,
        os::windows::process::CommandExt,
        process::Command,
        sync::atomic::{AtomicIsize, Ordering},
    };

    use windows::{
        Win32::{
            Globalization::GetUserDefaultLocaleName,
            UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        },
        core::{HSTRING, w},
    };
    use winit::{
        dpi::PhysicalSize,
        platform::windows::{IconExtWindows, WindowAttributesExtWindows},
        raw_window_handle::{
            DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
            Win32WindowHandle, WindowHandle,
        },
        window::Icon,
    };

    use super::{Path, PathBuf, Window, WindowAttributes};

    static OWNER: AtomicIsize = AtomicIsize::new(0);

    /// The window that file dialogs belong to, or else they could end up behind it.
    struct Owner;

    impl HasWindowHandle for Owner {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let window =
                NonZeroIsize::new(OWNER.load(Ordering::Relaxed)).ok_or(HandleError::Unavailable)?;
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(window));
            // SAFETY: Windows checks window handles on every use, so one that is no longer valid
            // makes the dialog fail instead of touching anything else.
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    impl HasDisplayHandle for Owner {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::windows())
        }
    }

    pub fn set_dialog_owner(window: &Window) {
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            OWNER.store(handle.hwnd.get(), Ordering::Relaxed);
        }
    }

    /// For problems that keep the app from starting; there is no console to print them to.
    pub fn show_error(text: &str) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("VibeImage")
            .set_description(text)
            .show();
    }

    pub fn pick_image() -> Option<PathBuf> {
        let mut extensions: Vec<&str> = codec::Format::ALL
            .iter()
            .flat_map(|format| format.extensions())
            .copied()
            .collect();
        extensions.push(document::PROJECT_EXTENSION);
        rfd::FileDialog::new()
            .set_parent(&Owner)
            .add_filter("Images", &extensions)
            .add_filter("All files", &["*"])
            .pick_file()
    }

    pub fn choose_save_path(name: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_parent(&Owner)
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

    /// A tag such as `en-US`.
    pub fn language() -> String {
        let mut name = [0; 85];
        // SAFETY: The function gets the buffer together with its length.
        let length = unsafe { GetUserDefaultLocaleName(&mut name) };
        let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
        String::from_utf16_lossy(&name[..length.min(name.len())])
    }

    /// Opens the system's print dialog for an image file.
    pub fn print(path: &Path) -> Result<(), String> {
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: Both strings are valid and end with a zero, and they outlive the call.
        let result = unsafe { ShellExecuteW(None, w!("print"), &path, None, None, SW_SHOWNORMAL) };
        // Values up to 32 are error codes instead of handles.
        if result.0 as usize > 32 {
            Ok(())
        } else {
            Err("Windows has no app that can print images".into())
        }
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
    use super::{Path, PathBuf, Window, WindowAttributes};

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

    pub fn set_dialog_owner(_: &Window) {}

    pub fn show_error(_: &str) {}

    pub fn run_installer(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn language() -> String {
        std::env::var("LANG").unwrap_or_default()
    }

    pub fn print(_: &Path) -> Result<(), String> {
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
    choose_save_path, language, move_to_recycle_bin, pick_image, print, run_installer,
    set_dialog_owner, show_error, show_in_folder, with_icon,
};
