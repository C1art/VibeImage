//! Shows the icon in the chosen color on shortcuts and files too.

use std::{
    ffi::c_void,
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE,
            },
            Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW},
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW,
            KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
            SHGetKnownFolderPath, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, w},
};

const SHORTCUT: &str = "VibeImage.lnk";
const PINNED: &str = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
/// The file types that the installer sets up. The second value is the small picture that Explorer
/// puts on thumbnails; without it, it would always be the first icon of the program.
const FILE_TYPES: [(PCWSTR, PCWSTR); 3] = [
    (
        w!(r"Software\Classes\VibeImage.Image\DefaultIcon"),
        PCWSTR::null(),
    ),
    (w!(r"Software\Classes\VibeImage.Image"), w!("TypeOverlay")),
    (
        w!(r"Software\Classes\VibeImage.Project\DefaultIcon"),
        PCWSTR::null(),
    ),
];

/// `icon` is the number of a resource. Slow, so it doesn't belong on the UI thread.
pub fn update(icon: u16) {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let mut has_changed = update_file_types(&program, icon);
    // SAFETY: Belongs to this thread alone, and is undone below.
    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok() {
        for shortcut in shortcuts() {
            has_changed |= update_shortcut(&shortcut, &program, icon).unwrap_or(false);
        }
        // SAFETY: Belongs to the successful call above, and everything made since is released.
        unsafe { CoUninitialize() };
    }
    if has_changed {
        // SAFETY: This kind of message has no parameters.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

fn update_file_types(program: &Path, icon: u16) -> bool {
    let wanted = format!("{},-{icon}", program.display());
    let mut has_changed = false;
    for (key, name) in FILE_TYPES {
        // The installer only sets up what the user asked for.
        let is_installed = read(key, PCWSTR::null()).is_some();
        if is_installed && read(key, name).as_deref() != Some(&wanted) {
            has_changed |= write(key, name, &wanted);
        }
    }
    has_changed
}

fn read(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buffer = [0_u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: Both strings end with a zero, and the buffer comes with its size in bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    result.ok().ok()?;
    Some(until_zero(&buffer))
}

fn write(key: PCWSTR, name: PCWSTR, value: &str) -> bool {
    let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: All strings end with a zero, and the value comes with its size in bytes.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            size_of_val(&*value) as u32,
        )
    };
    result.is_ok()
}

fn until_zero(text: &[u16]) -> String {
    let length = text.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&text[..length.unwrap_or(text.len())])
}

/// Those in the start menu and on the desktop, and whatever is pinned to the taskbar.
fn shortcuts() -> Vec<PathBuf> {
    let mut shortcuts: Vec<PathBuf> = [FOLDERID_Programs, FOLDERID_Desktop]
        .iter()
        .filter_map(known_folder)
        .map(|folder| folder.join(SHORTCUT))
        .filter(|path| path.exists())
        .collect();
    if let Some(folder) = known_folder(&FOLDERID_RoamingAppData)
        && let Ok(pinned) = fs::read_dir(folder.join(PINNED))
    {
        let is_shortcut = |path: &PathBuf| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        };
        shortcuts.extend(
            pinned
                .flatten()
                .map(|entry| entry.path())
                .filter(is_shortcut),
        );
    }
    shortcuts
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: The function returns a string that ends with a zero. It is copied before it is
    // freed, which is up to the caller.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0 as *const c_void));
        folder
    }
}

/// Leaves shortcuts to other programs alone. Returns whether it changed something.
fn update_shortcut(path: &Path, program: &Path, icon: u16) -> windows::core::Result<bool> {
    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let path = wide(path);
    let is_program =
        |text: &[u16]| until_zero(text).eq_ignore_ascii_case(&program.to_string_lossy());
    let wanted = -i32::from(icon);
    // SAFETY: COM is ready on this thread. All strings end with a zero, and they and the buffers
    // outlive the calls that use them.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(PCWSTR(path.as_ptr()), STGM_READWRITE)?;
        let mut text = [0_u16; 1024];
        link.GetPath(&mut text, std::ptr::null_mut(), 0)?;
        if !is_program(&text) {
            return Ok(false);
        }
        let mut index = 0;
        link.GetIconLocation(&mut text, &mut index)?;
        if index == wanted && is_program(&text) {
            return Ok(false);
        }
        link.SetIconLocation(&HSTRING::from(program), wanted)?;
        file.Save(PCWSTR::null(), true)?;
    }
    Ok(true)
}
