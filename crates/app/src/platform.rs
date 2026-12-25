//! Operating system features. Other systems are for development only and get simple stand-ins.

use std::path::{Path, PathBuf};

use style::ColorTheme;
use winit::window::{Window, WindowAttributes};

#[cfg(windows)]
mod shell_icon;

/// The icons in the program are numbered from 1 in this order, which build.rs decides.
const ICONS: &str = env!("ICONS");

/// The number that the icon in this color has as a resource of the program.
#[cfg_attr(not(windows), allow(dead_code))]
fn icon_number(theme: ColorTheme) -> u16 {
    let number = (1..)
        .zip(ICONS.split(','))
        .find_map(|(number, name)| (name == theme.id()).then_some(number));
    number.unwrap_or(1)
}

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
            Foundation::{HWND, RECT},
            Globalization::GetUserDefaultLocaleName,
            System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            UI::{
                Shell::ShellExecuteW,
                WindowsAndMessaging::{
                    FindWindowExW, GetWindowRect, IsWindowVisible, SW_SHOWNORMAL,
                },
            },
        },
        core::{HSTRING, PCWSTR, w},
    };
    use winit::{
        dpi::PhysicalSize,
        platform::windows::{IconExtWindows, WindowAttributesExtWindows, WindowExtWindows},
        raw_window_handle::{
            DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
            Win32WindowHandle, WindowHandle,
        },
        window::Icon,
    };

    use super::{ColorTheme, Path, PathBuf, Window, WindowAttributes, icon_number, shell_icon};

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

    fn icon(theme: ColorTheme, size: u32) -> Option<Icon> {
        Icon::from_resource(icon_number(theme), Some(PhysicalSize::new(size, size))).ok()
    }

    /// Shows the program's own icon in the title bar and the taskbar.
    pub fn with_icon(attributes: WindowAttributes, theme: ColorTheme) -> WindowAttributes {
        attributes
            .with_window_icon(icon(theme, 32))
            .with_taskbar_icon(icon(theme, 64))
    }

    pub fn set_icon(window: &Window, theme: ColorTheme) {
        window.set_window_icon(icon(theme, 32));
        window.set_taskbar_icon(icon(theme, 64));
    }

    /// The same for shortcuts and files in Explorer. Too slow for the UI thread.
    pub fn set_shell_icon(theme: ColorTheme) {
        shell_icon::update(icon_number(theme));
    }

    /// The corners of the app's other windows, so that a new one doesn't cover them exactly.
    pub fn other_windows(own: &Window) -> Vec<(i32, i32)> {
        // The class that winit gives all its windows. Those of other programs do no harm here.
        let class = w!("Window Class");
        let own = own.window_handle().map(|handle| handle.as_raw());
        let own = match own {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => 0,
        };
        let mut corners = Vec::new();
        let mut last = None;
        // SAFETY: The class name ends with a zero. The other window may be gone at any time, in
        // which case the functions fail without doing harm.
        while let Ok(window) = unsafe { FindWindowExW(None, last, class, PCWSTR::null()) }
            && window != HWND::default()
            && corners.len() < 100
        {
            last = Some(window);
            let mut area = RECT::default();
            // SAFETY: As above, and the rectangle is valid for writing.
            let is_visible = unsafe {
                IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut area).is_ok()
            };
            if is_visible && window.0 as isize != own {
                corners.push((area.left, area.top));
            }
        }
        corners
    }

    pub fn open_url(url: &str) -> Result<(), String> {
        let url = HSTRING::from(url);
        // SAFETY: Both strings are valid and end with a zero, and they outlive the call.
        let result = unsafe { ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL) };
        // Values up to 32 are error codes instead of handles.
        if result.0 as usize > 32 {
            Ok(())
        } else {
            Err("Windows has no app that can open links".into())
        }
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

    /// How many bytes programs can still get. `None` if that isn't known.
    pub fn free_memory() -> Option<u64> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..MEMORYSTATUSEX::default()
        };
        // SAFETY: The structure is valid for writing and says how large it is.
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status.ullAvailPageFile)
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
    use super::{ColorTheme, Path, PathBuf, Window, WindowAttributes};

    /// Answers every file dialog, because there are none here.
    const DIALOG_ANSWER: &str = "VIBEIMAGE_DIALOG_PATH";

    pub fn pick_image() -> Option<PathBuf> {
        std::env::var_os(DIALOG_ANSWER).map(PathBuf::from)
    }

    pub fn choose_save_path(name: &str, _: &str, _: &[&str]) -> Option<PathBuf> {
        pick_image().map(|path| path.with_file_name(name))
    }

    pub fn with_icon(attributes: WindowAttributes, _: ColorTheme) -> WindowAttributes {
        attributes
    }

    pub fn set_icon(_: &Window, _: ColorTheme) {}

    pub fn set_shell_icon(_: ColorTheme) {}

    pub fn other_windows(_: &Window) -> Vec<(i32, i32)> {
        Vec::new()
    }

    pub fn open_url(_: &str) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn set_dialog_owner(_: &Window) {}

    pub fn show_error(_: &str) {}

    pub fn run_installer(_: &Path) -> Result<(), String> {
        Err("only available on Windows".into())
    }

    pub fn language() -> String {
        std::env::var("LANG").unwrap_or_default()
    }

    pub fn free_memory() -> Option<u64> {
        None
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
    choose_save_path, free_memory, language, move_to_recycle_bin, open_url, other_windows,
    pick_image, print, run_installer, set_dialog_owner, set_icon, set_shell_icon, show_error,
    show_in_folder, with_icon,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_has_its_icon_in_the_program() {
        let mut numbers = ColorTheme::ALL.map(icon_number);
        numbers.sort_unstable();
        assert_eq!(numbers, [1, 2, 3, 4, 5, 6, 7]);
        // The one that Windows shows for the program.
        assert_eq!(icon_number(library::Settings::default().accent), 1);
    }
}
