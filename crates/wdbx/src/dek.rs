//! Durable per-block data-encryption keys for `RetentionClass::Encrypted` blocks.
//!
//! Each DEK lives in its own file `deks/<2hex>/<64hex>.dek`, wrapped with ChaCha20-Poly1305
//! under a node key-encryption key (`kek.cbor`, owner-only). The AAD binds the wrapped key to its
//! block id, so a wrapped key copied onto another block fails to unwrap. One file per block keeps
//! a put O(1) and makes erasure a single unlink. DEKs never enter the WAL, checkpoints or RPCs.
//!
//! Erasure is crash-safe through an `.erasing` intent marker: the marker is made durable, then
//! the DEK is destroyed, then the caller appends its Tombstone, then the marker is cleared. On
//! open, a leftover marker tells the store to finish the erase.

use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
use crate::error::{Result, WdbxError};
use crate::fsutil::{DurableWrites, ensure_private, fsync_dir, write_atomic_private};
use crate::schema::BlockId;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const DEK_AAD_PREFIX: &[u8] = b"wdbx-dek-v1";
const DEK_FILE_VERSION: u8 = 1;
const KEK_FILE_VERSION: u8 = 1;

#[derive(Serialize, Deserialize)]
struct KekFile {
    v: u8,
    kek_id: [u8; 8],
    kek: [u8; 32],
}

#[derive(Serialize, Deserialize)]
struct WrappedDek {
    v: u8,
    block_id: BlockId,
    kek_id: [u8; 8],
    nonce: [u8; 12],
    ct: Vec<u8>,
}

pub struct DekStore {
    root: PathBuf,
    kek: [u8; 32],
    kek_id: [u8; 8],
    cache: HashMap<BlockId, [u8; 32]>,
}

impl DekStore {
    /// Opens (creating on first use) the DEK directory and its KEK. An existing KEK readable by
    /// group or others is refused.
    pub fn open(root: &Path, kek_path: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let (kek, kek_id) = if kek_path.exists() {
            ensure_private(kek_path)?;
            let file: KekFile = from_canonical_bytes(&fs::read(kek_path)?)?;
            if file.v != KEK_FILE_VERSION {
                return Err(WdbxError::KeyError(format!(
                    "unsupported KEK file version {}",
                    file.v
                )));
            }
            if kek_id_of(&file.kek) != file.kek_id {
                return Err(WdbxError::KeyError(
                    "KEK id does not match KEK bytes".into(),
                ));
            }
            (file.kek, file.kek_id)
        } else {
            let mut kek = [0u8; 32];
            rand::fill(&mut kek);
            let kek_id = kek_id_of(&kek);
            let file = KekFile {
                v: KEK_FILE_VERSION,
                kek_id,
                kek,
            };
            write_atomic_private(kek_path, &to_canonical_bytes(&file)?)?;
            (kek, kek_id)
        };
        Ok(Self {
            root: root.to_path_buf(),
            kek,
            kek_id,
            cache: HashMap::new(),
        })
    }

    /// Stores the DEK for `block_id` atomically and durably (file and directory fsynced) before
    /// returning, whatever the WAL fsync policy: a WAL record that reaches disk must never point
    /// at a missing or torn key.
    pub fn put(&mut self, block_id: &BlockId, dek: &[u8; 32]) -> Result<()> {
        let bytes = self.wrap(block_id, dek)?;
        write_atomic_private(&self.dek_path(block_id), &bytes)?;
        self.cache.insert(*block_id, *dek);
        Ok(())
    }

    /// Stages the DEK for `block_id` into `writes`, for a batch that makes many keys durable with
    /// one device flush. The key is durable only once `writes.commit()` returns; call
    /// [`DekStore::remember`] after that, and append the WAL record only after that.
    pub fn stage_put(
        &self,
        block_id: &BlockId,
        dek: &[u8; 32],
        writes: &mut DurableWrites,
    ) -> Result<()> {
        writes.stage(self.dek_path(block_id), self.wrap(block_id, dek)?, true);
        Ok(())
    }

    /// Caches keys whose staged writes have been committed.
    pub fn remember(&mut self, keys: &[(BlockId, [u8; 32])]) {
        self.cache.extend(keys.iter().copied());
    }

    fn wrap(&self, block_id: &BlockId, dek: &[u8; 32]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 12];
        rand::fill(&mut nonce);
        let ct = self
            .cipher()
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: dek,
                    aad: &aad(block_id),
                },
            )
            .map_err(|e| WdbxError::Crypto(format!("DEK wrap failed: {e}")))?;
        to_canonical_bytes(&WrappedDek {
            v: DEK_FILE_VERSION,
            block_id: *block_id,
            kek_id: self.kek_id,
            nonce,
            ct,
        })
    }

    /// Returns the DEK for `block_id`, or `None` if it was never stored or has been destroyed.
    pub fn get(&mut self, block_id: &BlockId) -> Result<Option<[u8; 32]>> {
        if let Some(k) = self.cache.get(block_id) {
            return Ok(Some(*k));
        }
        let path = self.dek_path(block_id);
        if !path.exists() {
            return Ok(None);
        }
        let wrapped: WrappedDek = from_canonical_bytes(&fs::read(&path)?)?;
        if wrapped.v != DEK_FILE_VERSION || wrapped.kek_id != self.kek_id {
            return Err(WdbxError::Crypto(format!(
                "DEK for {} was wrapped by an unknown KEK or format",
                hex::encode(block_id)
            )));
        }
        if &wrapped.block_id != block_id {
            return Err(WdbxError::Crypto(format!(
                "DEK file for {} names another block",
                hex::encode(block_id)
            )));
        }
        let plain = self
            .cipher()
            .decrypt(
                &Nonce::from(wrapped.nonce),
                Payload {
                    msg: &wrapped.ct,
                    aad: &aad(block_id),
                },
            )
            .map_err(|_| {
                WdbxError::Crypto(format!(
                    "DEK for {} failed authentication",
                    hex::encode(block_id)
                ))
            })?;
        let dek: [u8; 32] = plain
            .as_slice()
            .try_into()
            .map_err(|_| WdbxError::Crypto("unwrapped DEK has wrong length".into()))?;
        self.cache.insert(*block_id, dek);
        Ok(Some(dek))
    }

    /// Destroys the DEK for `block_id` durably: overwrite, fsync, unlink, fsync the directory.
    /// Idempotent. This always syncs, whatever the WAL fsync policy.
    pub fn destroy(&mut self, block_id: &BlockId) -> Result<()> {
        self.cache.remove(block_id);
        let path = self.dek_path(block_id);
        if path.exists() {
            let len = fs::metadata(&path)?.len() as usize;
            let mut f = OpenOptions::new().write(true).open(&path)?;
            f.write_all(&vec![0u8; len])?;
            f.sync_all()?;
            drop(f);
            fs::remove_file(&path)?;
            if let Some(parent) = path.parent() {
                fsync_dir(parent)?;
            }
        }
        Ok(())
    }

    /// Durably records the intent to erase `block_id` before its DEK is destroyed.
    pub fn mark_erasing(&self, block_id: &BlockId) -> Result<()> {
        write_atomic_private(&self.marker_path(block_id), block_id)
    }

    pub fn clear_erasing(&self, block_id: &BlockId) -> Result<()> {
        let path = self.marker_path(block_id);
        if path.exists() {
            fs::remove_file(&path)?;
            fsync_dir(&self.root)?;
        }
        Ok(())
    }

    /// Block ids with an unfinished erase (crash between marker and Tombstone).
    pub fn pending_erasures(&self) -> Result<Vec<BlockId>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let p = entry?.path();
            if let Some(id) = parse_hex_name(&p, ".erasing") {
                out.push(id);
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// Every block id with a stored DEK.
    pub fn list_ids(&self) -> Result<Vec<BlockId>> {
        let mut out = Vec::new();
        for prefix in fs::read_dir(&self.root)? {
            let prefix = prefix?.path();
            if !prefix.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&prefix)? {
                if let Some(id) = parse_hex_name(&entry?.path(), ".dek") {
                    out.push(id);
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    pub fn contains(&self, block_id: &BlockId) -> bool {
        self.cache.contains_key(block_id) || self.dek_path(block_id).exists()
    }

    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(&Key::from(self.kek))
    }

    fn dek_path(&self, block_id: &BlockId) -> PathBuf {
        let h = hex::encode(block_id);
        self.root.join(&h[..2]).join(format!("{h}.dek"))
    }

    fn marker_path(&self, block_id: &BlockId) -> PathBuf {
        self.root.join(format!("{}.erasing", hex::encode(block_id)))
    }
}

fn aad(block_id: &BlockId) -> Vec<u8> {
    let mut a = Vec::with_capacity(DEK_AAD_PREFIX.len() + 32);
    a.extend_from_slice(DEK_AAD_PREFIX);
    a.extend_from_slice(block_id);
    a
}

fn kek_id_of(kek: &[u8; 32]) -> [u8; 8] {
    let d = Sha256::digest([b"wdbx-kek-id-v1".as_slice(), kek].concat());
    let mut id = [0u8; 8];
    id.copy_from_slice(&d[..8]);
    id
}

fn parse_hex_name(path: &Path, suffix: &str) -> Option<BlockId> {
    let name = path.file_name()?.to_str()?;
    let hex_part = name.strip_suffix(suffix)?;
    let bytes = hex::decode(hex_part).ok()?;
    bytes.as_slice().try_into().ok()
}
