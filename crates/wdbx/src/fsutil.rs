//! Filesystem primitives shared by the store: an exclusive process lock held for the lifetime of
//! its guard, and crash-safe atomic file replacement with owner-only permissions.

use crate::error::{Result, WdbxError};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

/// An exclusive advisory lock on `path`. The lock is held until the guard is dropped, which
/// closes the file. Locks are per open file description, so a second acquisition fails even
/// from the same process.
#[derive(Debug)]
pub struct DirLock {
    _file: File,
    path: PathBuf,
}

impl DirLock {
    pub fn acquire(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                _file: file,
                path: path.to_path_buf(),
            }),
            Err(TryLockError::WouldBlock) => Err(WdbxError::Locked(path.display().to_string())),
            Err(TryLockError::Error(e)) => Err(WdbxError::Io(e)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Flushes directory metadata so a preceding create, rename or unlink survives power loss.
pub fn fsync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

/// Atomically replaces `path` with `bytes`: write a fresh owner-only temp file, `fsync` it,
/// rename over the target, then `fsync` the parent directory.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| WdbxError::InvalidArgument(format!("no parent: {}", path.display())))?;
    fs::create_dir_all(parent)?;
    let tmp = tmp_sibling(path);
    let _ = fs::remove_file(&tmp);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    fsync_dir(parent)
}

/// Writes immutable content-addressed bytes durably; an existing target is left untouched.
pub fn write_durable_if_absent(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    let parent = path
        .parent()
        .ok_or_else(|| WdbxError::InvalidArgument(format!("no parent: {}", path.display())))?;
    fs::create_dir_all(parent)?;
    let tmp = tmp_sibling(path);
    let _ = fs::remove_file(&tmp);
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    fsync_dir(parent)
}

/// Rejects a secret file readable or writable by group or others.
pub fn ensure_private(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(WdbxError::KeyError(format!(
                "{} has permissions {:o}; expected owner-only (0600)",
                path.display(),
                mode & 0o777
            )));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn tmp_sibling(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}
