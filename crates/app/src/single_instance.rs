//! Hands files over to a window that is already open, if its settings ask for that.
//!
//! Such a window listens on a channel that only programs of the same user can reach: a named pipe
//! on Windows, and a socket elsewhere. A request is the path as UTF-8, or nothing to only bring the
//! window to the front.

use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// No path is anywhere near this long.
const MAX_REQUEST: u64 = 64 * 1024;

/// Returns whether another window took care of it.
pub fn hand_over(path: Option<&Path>) -> bool {
    let request = match path {
        Some(path) => path.to_str(),
        None => Some(""),
    };
    request.is_some_and(system::send)
}

/// Accepts requests until it is dropped.
pub struct Listener {
    stopped: Arc<AtomicBool>,
}

impl Listener {
    /// `None` if another window listens already, or if it isn't possible.
    pub fn start(deliver: impl Fn(Option<PathBuf>) + Send + 'static) -> Option<Self> {
        let mut channel = system::Channel::open()?;
        let stopped = Arc::new(AtomicBool::new(false));
        let is_stopped = Arc::clone(&stopped);
        thread::Builder::new()
            .name("single-window".into())
            .spawn(move || {
                while let Some(connection) = channel.accept() {
                    if is_stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut request = String::new();
                    let read = connection.take(MAX_REQUEST).read_to_string(&mut request);
                    if read.is_ok() {
                        deliver((!request.is_empty()).then(|| request.into()));
                    }
                }
            })
            .ok()?;
        Some(Self { stopped })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wakes the thread, which then sees that it should end.
        system::send("");
    }
}

#[cfg(windows)]
mod system {
    use std::{
        fs::{File, OpenOptions},
        io::Write,
        os::windows::io::FromRawHandle,
    };

    use windows::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
            },
            Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND},
            System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
            },
            UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
        },
        core::HSTRING,
    };

    use super::MAX_REQUEST;

    const PATIENCE_IN_MILLISECONDS: u32 = 500;

    fn pipe_name() -> String {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        format!(r"\\.\pipe\VibeImage-{user}")
    }

    pub fn send(request: &str) -> bool {
        let name = pipe_name();
        for _ in 0..3 {
            match OpenOptions::new().write(true).open(&name) {
                Ok(mut pipe) => {
                    // SAFETY: The function only takes a number. It lets the other window come to
                    // the front, which only the program that the user has just started may allow.
                    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                    return pipe.write_all(request.as_bytes()).is_ok();
                }
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                    // SAFETY: The name is a valid string that ends with a zero and outlives the
                    // call.
                    let _ = unsafe {
                        WaitNamedPipeW(&HSTRING::from(name.as_str()), PATIENCE_IN_MILLISECONDS)
                    };
                }
                Err(_) => return false,
            }
        }
        false
    }

    /// A pipe that waits for the next connection.
    struct Pipe(HANDLE);

    // SAFETY: Pipe handles may be used from any thread, and there is only one owner.
    unsafe impl Send for Pipe {}

    impl Drop for Pipe {
        fn drop(&mut self) {
            // SAFETY: The handle is open and belongs only to this value.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    impl Pipe {
        fn new(is_first: bool) -> Option<Self> {
            let mut mode = PIPE_ACCESS_INBOUND;
            if is_first {
                mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
            }
            // SAFETY: The name is a valid string that ends with a zero and outlives the call. The
            // default security lets only the same user write to the pipe.
            let handle = unsafe {
                CreateNamedPipeW(
                    &HSTRING::from(pipe_name()),
                    mode,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    0,
                    MAX_REQUEST as u32,
                    0,
                    None,
                )
            };
            (!handle.is_invalid()).then_some(Self(handle))
        }

        fn wait(&self) -> bool {
            // SAFETY: The handle is an open pipe, and no overlapped operation is asked for.
            match unsafe { ConnectNamedPipe(self.0, None) } {
                Ok(()) => true,
                // Someone was faster than this call, and may even be gone already. What they
                // wrote is still there.
                Err(error) => [ERROR_PIPE_CONNECTED, ERROR_NO_DATA]
                    .iter()
                    .any(|code| error.code() == code.to_hresult()),
            }
        }

        fn into_file(self) -> File {
            let handle = self.0;
            std::mem::forget(self);
            // SAFETY: The handle is open, and `forget` left the file as its only owner.
            unsafe { File::from_raw_handle(handle.0) }
        }
    }

    pub struct Channel(Pipe);

    impl Channel {
        pub fn open() -> Option<Self> {
            Pipe::new(true).map(Self)
        }

        pub fn accept(&mut self) -> Option<File> {
            while !self.0.wait() {
                self.0 = Pipe::new(false)?;
            }
            // Ready before this one is read, so that nobody finds the channel closed.
            let next = Pipe::new(false)?;
            Some(std::mem::replace(&mut self.0, next).into_file())
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::{
        fs,
        io::Write,
        os::unix::net::{UnixListener, UnixStream},
        path::PathBuf,
        time::Duration,
    };

    fn path() -> Option<PathBuf> {
        Some(library::data_folder().ok()?.join("window.sock"))
    }

    pub fn send(request: &str) -> bool {
        path()
            .and_then(|path| UnixStream::connect(path).ok())
            .is_some_and(|mut stream| stream.write_all(request.as_bytes()).is_ok())
    }

    pub struct Channel(UnixListener);

    impl Channel {
        pub fn open() -> Option<Self> {
            let path = path()?;
            if UnixStream::connect(&path).is_ok() {
                return None;
            }
            // Nobody answers, so it was left behind.
            let _ = fs::remove_file(&path);
            UnixListener::bind(path).ok().map(Self)
        }

        pub fn accept(&mut self) -> Option<UnixStream> {
            let (stream, _) = self.0.accept().ok()?;
            stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
            Some(stream)
        }
    }
}
