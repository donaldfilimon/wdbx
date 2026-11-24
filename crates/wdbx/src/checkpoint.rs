//! Periodic Canonical CBOR checkpoints for fast startup without replaying full WAL.

use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
use crate::error::Result;
use crate::pattern::PatternTable;
use crate::schema::WDBXBlock;
use crate::shard::Snapshot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkpoint {
    pub seq: u64,
    pub wal_head_hash: [u8; 32],
    pub index_root_hash: [u8; 32],
    pub blocks: Vec<WDBXBlock>,
    #[serde(default)]
    pub pattern_tables: Vec<PatternTable>,
    pub payload_sha256: [u8; 32],
}

pub fn save_checkpoint(dir: &Path, snap: &Snapshot) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut blocks = Vec::with_capacity(snap.total_blocks());
    for shard in &snap.shards {
        for blk in shard.iter_blocks() {
            blocks.push(blk.clone());
        }
    }
    blocks.sort_by_key(|b| b.seq);
    let pattern_tables: Vec<PatternTable> = snap
        .pattern_tables
        .values()
        .map(|t| (**t).clone())
        .collect();
    let body_bytes = to_canonical_bytes(&(&blocks, &pattern_tables))?;
    let payload_sha256: [u8; 32] = Sha256::digest(&body_bytes).into();
    let ckpt = Checkpoint {
        seq: snap.seq,
        wal_head_hash: snap.wal_head_hash,
        index_root_hash: snap.index_root_hash(),
        blocks,
        pattern_tables,
        payload_sha256,
    };
    let encoded = to_canonical_bytes(&ckpt)?;
    let path = dir.join(format!("ckpt-{:010}.cbor", snap.seq));
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &encoded)?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

pub fn load_latest_checkpoint(dir: &Path) -> Result<Option<Checkpoint>> {
    load_latest_checkpoint_where(dir, |_| true)
}

/// The newest intact checkpoint that `accept` agrees with; older ones are tried in turn.
pub fn load_latest_checkpoint_where(
    dir: &Path,
    accept: impl Fn(&Checkpoint) -> bool,
) -> Result<Option<Checkpoint>> {
    if !dir.exists() {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str())
            && let Some(num_str) = name
                .strip_prefix("ckpt-")
                .and_then(|s| s.strip_suffix(".cbor"))
            && let Ok(seq) = num_str.parse::<u64>()
        {
            candidates.push((seq, p));
        }
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in candidates {
        if let Ok(bytes) = fs::read(&path)
            && let Ok(ckpt) = from_canonical_bytes::<Checkpoint>(&bytes)
        {
            if let Ok(body_bytes) = to_canonical_bytes(&(&ckpt.blocks, &ckpt.pattern_tables)) {
                let actual: [u8; 32] = Sha256::digest(&body_bytes).into();
                if actual == ckpt.payload_sha256 {
                    if accept(&ckpt) {
                        return Ok(Some(ckpt));
                    }
                    continue;
                }
            }
            if ckpt.pattern_tables.is_empty()
                && let Ok(legacy_bytes) = to_canonical_bytes(&ckpt.blocks)
            {
                let legacy_actual: [u8; 32] = Sha256::digest(&legacy_bytes).into();
                if legacy_actual == ckpt.payload_sha256 && accept(&ckpt) {
                    return Ok(Some(ckpt));
                }
            }
        }
    }
    Ok(None)
}
