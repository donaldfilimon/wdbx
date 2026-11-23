//! Content-addressed blob store (`blobs/<2-hex>/<sha256>`) for raw observation traces.

use crate::error::{Result, WdbxError};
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
        let digest: [u8; 32] = Sha256::digest(data).into();
        let path = self.blob_path(&digest);
        if !path.exists() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let tmp = path.with_extension("tmp");
            fs::write(&tmp, data)?;
            fs::rename(&tmp, &path)?;
        }
        Ok(BlobRef {
            sha256: digest,
            media_type: media_type.to_owned(),
            byte_len: data.len() as u64,
        })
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

    fn blob_path(&self, digest: &[u8; 32]) -> PathBuf {
        let hex_str = hex::encode(digest);
        self.root.join(&hex_str[..2]).join(hex_str)
    }
}

pub fn ensure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    Ok(())
}
