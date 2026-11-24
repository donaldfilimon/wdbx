//! Content-addressed blob store (`blobs/<2-hex>/<sha256>`) for raw observation traces.

use crate::error::{Result, WdbxError};
use crate::fsutil::DurableWrites;
use crate::schema::BlobRef;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn put(&self, media_type: &str, data: &[u8]) -> Result<BlobRef> {
        let (blob_ref, path) = self.blob_ref(media_type, data);
        if !self.refresh_if_intact(&path, &blob_ref.sha256, blob_ref.byte_len)? {
            crate::fsutil::write_durable_if_absent(&path, data)?;
        }
        Ok(blob_ref)
    }

    /// Like [`BlobStore::put`], but stages a new blob into `writes` so a batch of blobs becomes
    /// durable with one device flush. The blob exists only once `writes.commit()` returns.
    pub fn stage(
        &self,
        media_type: &str,
        data: Vec<u8>,
        writes: &mut DurableWrites,
    ) -> Result<BlobRef> {
        let (blob_ref, path) = self.blob_ref(media_type, &data);
        if !self.refresh_if_intact(&path, &blob_ref.sha256, blob_ref.byte_len)? {
            writes.stage(path, data, false);
        }
        Ok(blob_ref)
    }

    fn blob_ref(&self, media_type: &str, data: &[u8]) -> (BlobRef, PathBuf) {
        let digest: [u8; 32] = Sha256::digest(data).into();
        let blob_ref = BlobRef {
            sha256: digest,
            media_type: media_type.to_owned(),
            byte_len: data.len() as u64,
        };
        (blob_ref, self.blob_path(&digest))
    }

    /// An existing blob is kept when its bytes still hash to its address (a staged batch that
    /// crashed before committing can leave a torn file there). Re-upload refreshes its mtime so the
    /// GC age floor protects it again. Returns whether it was kept.
    fn refresh_if_intact(&self, path: &Path, digest: &[u8; 32], len: u64) -> Result<bool> {
        if !path.exists() {
            return Ok(false);
        }
        // A torn file is usually short, so check the length before streaming the hash.
        let intact = fs::metadata(path)?.len() == len && {
            use std::io::Read;
            let mut hasher = Sha256::new();
            let mut file = fs::File::open(path)?;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            let actual: [u8; 32] = hasher.finalize().into();
            &actual == digest
        };
        if !intact {
            fs::remove_file(path)?;
            return Ok(false);
        }
        fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_modified(std::time::SystemTime::now())?;
        Ok(true)
    }

    pub fn get_verified(&self, digest: &[u8; 32]) -> Result<Vec<u8>> {
        let path = self.blob_path(digest);
        if !path.exists() {
            return Err(WdbxError::NotFound(format!("blob {}", hex::encode(digest))));
        }
        let bytes = fs::read(&path)?;
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if &actual != digest {
            return Err(WdbxError::DigestMismatch {
                seq: 0,
                detail: format!("blob {} failed sha256 verification", hex::encode(digest)),
            });
        }
        Ok(bytes)
    }

    /// Auditable garbage collection for unreferenced blobs.
    pub fn gc(&self, live_digests: &HashSet<[u8; 32]>) -> Result<usize> {
        let mut removed = 0usize;
        if !self.root.exists() {
            return Ok(0);
        }
        for prefix_entry in fs::read_dir(&self.root)? {
            let prefix_path = prefix_entry?.path();
            if !prefix_path.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&prefix_path)? {
                let p = entry?.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str())
                    && let Ok(bytes) = hex::decode(name)
                    && let Ok(digest) = <[u8; 32]>::try_from(bytes.as_slice())
                    && !live_digests.contains(&digest)
                {
                    fs::remove_file(p)?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// Removes unreferenced blobs last modified at least `min_age` ago. The age floor protects a
    /// blob uploaded with `put_blob` whose referencing block has not been written yet.
    pub fn gc_older_than(
        &self,
        live_digests: &HashSet<[u8; 32]>,
        min_age: std::time::Duration,
    ) -> Result<usize> {
        let mut removed = 0usize;
        if !self.root.exists() {
            return Ok(0);
        }
        let now = std::time::SystemTime::now();
        for prefix_entry in fs::read_dir(&self.root)? {
            let prefix_path = prefix_entry?.path();
            if !prefix_path.is_dir() {
                continue;
            }
            let mut removed_here = false;
            for entry in fs::read_dir(&prefix_path)? {
                let entry = entry?;
                let p = entry.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                // A `<digest>.tmp` is a write that never reached its rename (a crash); it is never
                // live, and `min_age` below protects one that is still being written.
                let is_tmp = name.ends_with(".tmp");
                if !is_tmp {
                    let Some(digest) = hex::decode(name)
                        .ok()
                        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
                    else {
                        continue;
                    };
                    if live_digests.contains(&digest) {
                        continue;
                    }
                }
                let age = entry
                    .metadata()?
                    .modified()
                    .ok()
                    .and_then(|m| now.duration_since(m).ok())
                    .unwrap_or_default();
                if age >= min_age {
                    fs::remove_file(&p)?;
                    removed += 1;
                    removed_here = true;
                }
            }
            if removed_here {
                crate::fsutil::fsync_dir(&prefix_path)?;
            }
        }
        Ok(removed)
    }

    fn blob_path(&self, digest: &[u8; 32]) -> PathBuf {
        let hex_str = hex::encode(digest);
        self.root.join(&hex_str[..2]).join(hex_str)
    }
}

pub fn ensure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    Ok(())
}
