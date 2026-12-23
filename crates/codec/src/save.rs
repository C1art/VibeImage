use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
};

use crate::CodecError;

/// Writes a file so that `path` holds either its old content or all of the new content.
///
/// `verify` gets the bytes read back from disk and decides whether they are good.
pub fn save_file(
    path: &Path,
    bytes: &[u8],
    verify: impl FnOnce(&[u8]) -> bool,
) -> Result<(), CodecError> {
    let temporary = temporary_path(path);
    let result = write_verified(&temporary, bytes, verify)
        .and_then(|()| fs::rename(&temporary, path).map_err(CodecError::from));
    if result.is_err() {
        // The original error matters more than a leftover temporary file.
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn write_verified(
    path: &Path,
    bytes: &[u8],
    verify: impl FnOnce(&[u8]) -> bool,
) -> Result<(), CodecError> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if verify(&fs::read(path)?) {
        Ok(())
    } else {
        Err(CodecError::VerificationFailed)
    }
}

/// In the target's own folder, since renaming across drives isn't atomic.
fn temporary_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".vibeimage-{}-{unique}.tmp", process::id()))
}
