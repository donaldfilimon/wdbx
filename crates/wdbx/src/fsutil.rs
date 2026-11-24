//! Filesystem primitives shared by the store: an exclusive process lock held for the lifetime of
//! its guard, crash-safe atomic file replacement with owner-only permissions, and
//! [`DurableWrites`], which makes many new files durable with one device flush.

use crate::error::{Result, WdbxError};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

thread_local! {
    static DEVICE_FLUSHES: Cell<u64> = const { Cell::new(0) };
}

/// Full device flushes (`fsync` that also empties the drive cache) issued by this thread through
/// this module. Instrumentation for tests that check a write path's flush count.
#[doc(hidden)]
pub fn device_flushes_on_this_thread() -> u64 {
    DEVICE_FLUSHES.with(Cell::get)
}

/// Flushes `f`'s data and metadata to permanent storage (on Apple platforms std issues
/// `F_FULLFSYNC`, which also empties the drive cache).
fn full_sync(f: &File) -> Result<()> {
    DEVICE_FLUSHES.with(|c| c.set(c.get() + 1));
    f.sync_all()?;
    Ok(())
}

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
        full_sync(&File::open(dir)?)?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

/// Creates and returns the directory that holds `path`. A bare file name lives in the current
/// directory, which `Path::parent` reports as `""`; that cannot be opened to sync it, so it is
/// returned as `.`.
fn ensure_parent_dir(path: &Path) -> Result<&Path> {
    let parent = path
        .parent()
        .ok_or_else(|| WdbxError::InvalidArgument(format!("no parent: {}", path.display())))?;
    if parent.as_os_str().is_empty() {
        return Ok(Path::new("."));
    }
    fs::create_dir_all(parent)?;
    Ok(parent)
}

/// Atomically replaces `path` with `bytes`: write a fresh owner-only temp file, `fsync` it,
/// rename over the target, then `fsync` the parent directory.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = ensure_parent_dir(path)?;
    let tmp = tmp_sibling(path);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    full_sync(&f)?;
    drop(f);
    fs::rename(&tmp, path)?;
    fsync_dir(parent)
}

/// Writes immutable content-addressed bytes durably; an existing target is left untouched.
pub fn write_durable_if_absent(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    let parent = ensure_parent_dir(path)?;
    let tmp = tmp_sibling(path);
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    f.write_all(bytes)?;
    full_sync(&f)?;
    drop(f);
    fs::rename(&tmp, path)?;
    fsync_dir(parent)
}

struct StagedFile {
    path: PathBuf,
    bytes: Vec<u8>,
    private: bool,
}

/// A set of new files that become durable together: [`DurableWrites::commit`] returns only once
/// every staged file and its directory entry is on permanent storage, so a caller may then append
/// the WAL record that refers to them.
///
/// Each file is written to a temp sibling and renamed into place, exactly like
/// [`write_atomic_private`]. What changes is the flushing. On Apple platforms each file and each
/// distinct parent directory gets a plain `fsync(2)`, which moves it to the drive without
/// emptying the drive cache, and the commit ends with one `F_FULLFSYNC` per storage device.
/// Apple's `fcntl(2)` documents `F_FULLFSYNC` as asking the drive to flush all buffered data to
/// permanent storage, which covers the earlier plain `fsync`s; that device-wide reading is what
/// makes the batch durable. Elsewhere `fsync` is already a full flush, so every file and
/// directory is synced exactly as by [`write_atomic_private`].
///
/// A crash before `commit` returns can leave some staged files missing or, at worst, torn; they
/// are unreferenced (the WAL record comes later), so callers must not depend on them until it
/// returns.
#[derive(Default)]
pub struct DurableWrites {
    files: Vec<StagedFile>,
}

impl DurableWrites {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stages `bytes` to replace `path`; `private` creates it owner-only (0600).
    pub fn stage(&mut self, path: PathBuf, bytes: Vec<u8>, private: bool) {
        self.files.push(StagedFile {
            path,
            bytes,
            private,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn commit(self) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        let mut dirs = BTreeSet::new();
        for file in &self.files {
            let parent = ensure_parent_dir(&file.path)?;
            let tmp = tmp_sibling(&file.path);
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            if file.private {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            #[cfg(not(unix))]
            let _ = file.private;
            let mut f = opts.open(&tmp)?;
            f.write_all(&file.bytes)?;
            write_out(&f)?;
            drop(f);
            fs::rename(&tmp, &file.path)?;
            dirs.insert(parent.to_path_buf());
        }
        // Directory entries, then one drive-cache flush per storage device.
        #[cfg(unix)]
        {
            use std::collections::BTreeMap;
            use std::os::unix::fs::MetadataExt;
            let mut devices: BTreeMap<u64, File> = BTreeMap::new();
            for dir in &dirs {
                let d = File::open(dir)?;
                write_out(&d)?;
                let dev = d.metadata()?.dev();
                devices.entry(dev).or_insert(d);
            }
            for d in devices.values() {
                flush_device(d)?;
            }
        }
        #[cfg(not(unix))]
        let _ = dirs;
        Ok(())
    }
}

/// Moves `f` to the storage device. On Apple platforms this is a plain `fsync(2)` that leaves the
/// drive cache to [`flush_device`]; elsewhere it is the full sync.
fn write_out(f: &File) -> Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        rustix::fs::fsync(f).map_err(std::io::Error::from)?;
        Ok(())
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        full_sync(f)
    }
}

/// Empties the drive cache of the device holding `f` (`F_FULLFSYNC`). A no-op elsewhere, where
/// [`write_out`] already flushed fully.
#[cfg(unix)]
fn flush_device(f: &File) -> Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        DEVICE_FLUSHES.with(|c| c.set(c.get() + 1));
        rustix::fs::fcntl_fullfsync(f).map_err(std::io::Error::from)?;
    }
    #[cfg(not(target_vendor = "apple"))]
    let _ = f;
    Ok(())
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

/// A temp name unique to this writer (process id plus a counter), so concurrent writers of the
/// same target never share or delete each other's temp file. It still ends in `.tmp`, which is
/// what blob GC collects after a crash.
fn tmp_sibling(path: &Path) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tmp_race_tests {
    use super::*;

    /// Many writers of identical bytes to one path must all succeed (no shared temp name).
    #[test]
    fn concurrent_identical_durable_writes_do_not_collide() {
        for round in 0..40 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("ab").join(format!("{round:064x}"));
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                let hs: Vec<_> = (0..8)
                    .map(|_| {
                        s.spawn(|| {
                            barrier.wait();
                            write_durable_if_absent(&path, b"identical bytes")
                        })
                    })
                    .collect();
                for h in hs {
                    h.join().unwrap().expect("every concurrent writer succeeds");
                }
            });
            assert_eq!(fs::read(&path).unwrap(), b"identical bytes");
        }
    }
}
