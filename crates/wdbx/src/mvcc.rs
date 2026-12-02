//! MVCC Snapshot Engine, WAL + Checkpoint Replay, Global & Collection Rewind, and Verification.

use crate::anomaly::{AnomalyReport, detect_l2_anomaly};
use crate::approx::{ApproxCache, SearchMode};
use crate::blobs::BlobStore;
use crate::cbor::{CANONICAL_PROFILE_ID, from_canonical_bytes, to_canonical_bytes};
use crate::checkpoint::{Checkpoint, load_latest_checkpoint_where, save_checkpoint};
use crate::crypto::{
    KeyCheckOutcome, KeyRecord, KeyRegistry, NodeSigner, SealedPayload, encrypt_with_new_key,
};
use crate::dek::DekStore;
use crate::error::{Result, WdbxError};
use crate::fsutil::{DirLock, DurableWrites};
use crate::index::{IndexHit, Metric};
use crate::pattern::{
    ComplexityClass, PatternEntry, PatternExclusion, PatternInsert, PatternMatch, PatternQuery,
    PatternQueryResult, PatternTableMeta, authorize_table, compute_exact_digest,
    compute_pattern_auth_id,
};
use crate::retrieval::{RetrievalQuery, RetrievalResult, retrieve as run_retrieve};
use crate::schema::{
    BlobRef, BlockDraft, BlockId, ProvEdge, Provenance, RetentionClass, SCHEMA_VERSION, WDBXBlock,
    WalKind, WalPayload, WalRecord,
};
use crate::search::parallel_search;
use crate::shard::Snapshot;
use crate::wal::{FsyncPolicy, WalOpenReport, WalWriter, verify_wal_segments};
use crate::write_gate::{
    WriteGateConfig, WriteGateDecision, WriteGateSignals, evaluate_write_gate,
};
use arc_swap::ArcSwap;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Media type of the blob holding an `Encrypted` block's sealed text.
pub const SEALED_MEDIA_TYPE: &str = "application/wdbx-sealed-cbor";

#[derive(Debug, Clone)]
pub struct DbOptions {
    pub num_shards: usize,
    pub fsync_policy: FsyncPolicy,
    pub checkpoint_interval: u64,
    pub write_gate: WriteGateConfig,
}

impl Default for DbOptions {
    fn default() -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        Self {
            num_shards: cores.clamp(1, 16),
            fsync_policy: FsyncPolicy::Always,
            checkpoint_interval: 500,
            write_gate: WriteGateConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbStats {
    pub head_seq: u64,
    pub wal_head_hash: [u8; 32],
    pub index_root_hash: [u8; 32],
    pub num_shards: usize,
    pub total_blocks: usize,
    pub total_vectors: usize,
    pub collections: BTreeMap<String, usize>,
    #[serde(default)]
    pub pattern_tables: BTreeMap<String, usize>,
    pub active_key_id: String,
    pub truncated_tail_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyIssue {
    pub seq: u64,
    pub block_id: Option<BlockId>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub ok: bool,
    pub wal_records_checked: usize,
    pub blocks_checked: usize,
    pub index_root_hash: [u8; 32],
    pub issues: Vec<VerifyIssue>,
}

/// What `Db::open` found and repaired while reconciling sealing keys with the WAL.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// Live `Encrypted` blocks whose DEK is absent (created before DEKs were persisted, or lost).
    pub missing_deks: Vec<BlockId>,
    /// Erasures interrupted after the DEK was destroyed but before the Tombstone was logged.
    /// The data is already unrecoverable; calling `crypto_erase` again logs the Tombstone.
    pub pending_erasures: Vec<BlockId>,
    /// DEKs removed because no `PutBlock` for them reached the WAL (crash before append).
    pub orphan_deks_removed: usize,
}

struct WriterState {
    wal: WalWriter,
    keys: KeyRegistry,
    records: Vec<WalRecord>,
    deks: DekStore,
    records_since_ckpt: u64,
}

pub struct Db {
    _lock: DirLock,
    dir: PathBuf,
    options: DbOptions,
    current: ArcSwap<Snapshot>,
    writer: Mutex<WriterState>,
    blobs: BlobStore,
    open_report: WalOpenReport,
    recovery: RecoveryReport,
    approx: ApproxCache,
    replica: Option<[u8; 32]>,
    checkpoint_error: Mutex<Option<String>>,
    #[cfg(test)]
    loaded_checkpoint_seq: Option<u64>,
}

impl Db {
    pub fn open(dir: impl AsRef<Path>, options: DbOptions) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        Self::open_inner(dir, options, false)
    }

    /// Opens (or creates) a read-only replica of the leader whose replication public key is
    /// `leader_pubkey`. The pin is persisted; reopening with another key fails. Every write
    /// method returns `WdbxError::ReadOnly`; state changes only through `apply_replicated`.
    pub fn open_replica(
        dir: impl AsRef<Path>,
        options: DbOptions,
        leader_pubkey: [u8; 32],
    ) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let mut db = Self::open_inner(dir, options, true)?;
        crate::replica::ReplicaConfig::load_or_pin(&db.dir, leader_pubkey)?;
        db.replica = Some(leader_pubkey);
        Ok(db)
    }

    fn open_inner(dir: PathBuf, options: DbOptions, as_replica: bool) -> Result<Self> {
        // Held for the lifetime of `Db`: taken before any file in the store is read or created.
        let lock = DirLock::acquire(&dir.join("wdbx.lock"))?;
        if !as_replica && dir.join("replica.cbor").exists() {
            return Err(WdbxError::ReadOnly(format!(
                "{} is a replica; open it with Db::open_replica",
                dir.display()
            )));
        }
        let wal_dir = dir.join("wal");
        let ckpt_dir = dir.join("checkpoints");
        let keys_path = dir.join("keys.cbor");
        let blobs = BlobStore::open(dir.join("blobs"))?;

        let now_ms = current_unix_ms();
        let keys = KeyRegistry::load_or_create(&keys_path, now_ms)?;
        let (wal, records, open_report) = WalWriter::open(&wal_dir, options.fsync_policy)?;

        // Load latest valid checkpoint if applicable, else rebuild from genesis.
        let mut snap = Snapshot::empty(options.num_shards);
        let mut start_seq = 0u64;

        let has_global_revert_after_ckpt = |ckpt_seq: u64| -> bool {
            records
                .iter()
                .any(|r| r.seq > ckpt_seq && r.kind == WalKind::RevertGlobal)
        };

        // A checkpoint is only a shortcut through this store's own WAL: it must end exactly at a
        // record of that WAL (same seq, same chained hash). One copied from another store, or one
        // that outlived a crash which lost the WAL tail it described, is skipped.
        let matches_wal = |ckpt: &Checkpoint| -> bool {
            ckpt.seq <= wal.head_seq
                && !has_global_revert_after_ckpt(ckpt.seq)
                && (ckpt.seq == 0
                    || records
                        .iter()
                        .find(|r| r.seq == ckpt.seq)
                        .is_some_and(|r| r.hash == ckpt.wal_head_hash))
        };
        let checkpoint = load_latest_checkpoint_where(&ckpt_dir, matches_wal)?;
        #[cfg(test)]
        let loaded_checkpoint_seq = checkpoint.as_ref().map(|ckpt| ckpt.seq);
        if let Some(ckpt) = checkpoint {
            for blk in ckpt.blocks {
                snap.apply_put(blk)?;
            }
            for tbl in ckpt.pattern_tables {
                snap.restore_pattern_table(tbl);
            }
            snap.seq = ckpt.seq;
            snap.wal_head_hash = ckpt.wal_head_hash;
            start_seq = ckpt.seq;
        }

        let mut keys_mut = keys;
        for rec in &records {
            if rec.seq <= start_seq {
                if rec.kind == WalKind::KeyEvent
                    && let Ok(WalPayload::KeyEvent { record }) =
                        from_canonical_bytes::<WalPayload>(&rec.payload_bytes)
                {
                    keys_mut.register_external_key(record);
                }
                continue;
            }
            apply_wal_record_to_snapshot(
                &mut snap,
                rec,
                &records,
                &mut keys_mut,
                options.num_shards,
            )?;
        }

        let mut deks = DekStore::open(&dir.join("deks"), &dir.join("kek.cbor"))?;
        let recovery = reconcile_deks(&mut deks, &records, &snap)?;

        Ok(Self {
            _lock: lock,
            dir,
            options,
            current: ArcSwap::from_pointee(snap),
            writer: Mutex::new(WriterState {
                wal,
                keys: keys_mut,
                records,
                deks,
                records_since_ckpt: 0,
            }),
            blobs,
            open_report,
            recovery,
            approx: ApproxCache::default(),
            replica: None,
            checkpoint_error: Mutex::new(None),
            #[cfg(test)]
            loaded_checkpoint_seq,
        })
    }

    /// Garbage-collects blobs that no record in WAL history references, plus sealed payloads of
    /// erased blocks (their key is gone, so the ciphertext is dead weight). History, not the live
    /// snapshot, defines liveness because a rewind can bring a hidden block back. Blobs younger
    /// than `min_age` are kept so an upload awaiting its block is never collected.
    pub fn gc_blobs(&self, min_age: std::time::Duration) -> Result<usize> {
        self.writable()?;
        let st = self.writer.lock().unwrap();
        let mut erased = std::collections::HashSet::new();
        for r in &st.records {
            if r.kind == WalKind::Tombstone
                && let Ok(WalPayload::Tombstone { block_id, .. }) =
                    from_canonical_bytes::<WalPayload>(&r.payload_bytes)
            {
                erased.insert(block_id);
            }
        }
        let mut live = std::collections::HashSet::new();
        for r in &st.records {
            if let Some(b) = decode_put(r)? {
                for blob in &b.observation_refs {
                    let dead_seal =
                        blob.media_type == SEALED_MEDIA_TYPE && erased.contains(&b.block_id);
                    if !dead_seal {
                        live.insert(blob.sha256);
                    }
                }
            }
        }
        self.blobs.gc_older_than(&live, min_age)
    }

    /// Advances the published snapshot's head to `rec` for records that change no block state
    /// (key events), so readers, `stats()` and replication see the true WAL head.
    fn publish_head_locked(&self, rec: &WalRecord) {
        let mut next = (*self.current.load_full()).clone();
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;
        self.current.store(Arc::new(next));
    }

    /// The WAL head `(seq, hash)`: cheap, and always the true end of the log.
    pub fn wal_head(&self) -> (u64, [u8; 32]) {
        let st = self.writer.lock().unwrap();
        (st.wal.head_seq, st.wal.head_hash)
    }

    pub fn is_replica(&self) -> bool {
        self.replica.is_some()
    }

    fn writable(&self) -> Result<()> {
        if self.replica.is_some() {
            return Err(WdbxError::ReadOnly("writes must go to the leader".into()));
        }
        Ok(())
    }

    /// Leader: exact on-disk bytes of records starting at `from_seq`, at most `max` records and,
    /// beyond the first record, at most `max_bytes` in total.
    pub fn wal_frames(&self, from_seq: u64, max: usize, max_bytes: usize) -> Result<Vec<Vec<u8>>> {
        let st = self.writer.lock().unwrap();
        let Ok(start) = usize::try_from(from_seq.saturating_sub(1)) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut bytes = 0usize;
        for rec in st.records.iter().skip(start).take(max) {
            let f = crate::wal::encode_frame(rec)?;
            if !out.is_empty() && bytes + f.len() > max_bytes {
                break;
            }
            bytes += f.len();
            out.push(f);
        }
        Ok(out)
    }

    /// Hash of the record at `seq` (all zeros for seq 0), if it exists.
    pub fn wal_hash_at(&self, seq: u64) -> Option<[u8; 32]> {
        if seq == 0 {
            return Some([0u8; 32]);
        }
        let idx = usize::try_from(seq - 1).ok()?;
        let st = self.writer.lock().unwrap();
        st.records.get(idx).map(|r| r.hash)
    }

    /// Public records of every block-signing key this store knows.
    pub fn key_records(&self) -> Vec<KeyRecord> {
        let st = self.writer.lock().unwrap();
        st.keys.list().into_iter().cloned().collect()
    }

    /// Replica: installs the leader's signed block-key registry (handshake).
    pub fn install_leader_registry(&self, reg: &crate::replica::SignedRegistry) -> Result<usize> {
        let pin = self
            .replica
            .ok_or_else(|| WdbxError::InvalidArgument("not a replica".into()))?;
        reg.verify(&pin)?;
        let mut st = self.writer.lock().unwrap();
        // A stale (replayed) registry must never undo a rotation, revocation or compromise.
        let rank = |r: &KeyRecord| -> u8 {
            match r.status {
                crate::crypto::KeyStatus::Active => 0,
                crate::crypto::KeyStatus::Rotated => 1,
                crate::crypto::KeyStatus::Revoked => 2,
            }
            .max(if r.compromised { 3 } else { 0 })
        };
        for r in &reg.records {
            let keep_existing = st
                .keys
                .get(&r.key_id)
                .is_some_and(|cur| rank(cur) > rank(r));
            if !keep_existing {
                st.keys.register_external_key(r.clone());
            }
        }
        st.keys.save(&self.dir.join("keys.cbor"))?;
        Ok(reg.records.len())
    }

    /// Verifies attested frames against local history, then appends and applies the new suffix.
    /// A retry may include already applied frames, which must match the stored bytes exactly.
    /// Returns the local head seq, including when all the frames were already applied.
    pub fn apply_replicated(
        &self,
        frames: &[Vec<u8>],
        att: &crate::replica::Attestation,
    ) -> Result<u64> {
        let pin = self
            .replica
            .ok_or_else(|| WdbxError::InvalidArgument("not a replica".into()))?;
        att.verify(&pin, frames)?;
        let mut recs = Vec::with_capacity(frames.len());
        for f in frames {
            let r = crate::wal::decode_frame(f).map_err(|e| WdbxError::ReplicationRejected {
                seq: att.seq,
                detail: e.to_string(),
            })?;
            recs.push(r);
        }
        let mut st = self.writer.lock().unwrap();
        let Some(last) = recs.last() else {
            return Ok(st.wal.head_seq);
        };
        if last.seq != att.seq || last.hash != att.head_hash {
            return Err(WdbxError::ReplicationRejected {
                seq: last.seq,
                detail: "attested head does not match the last frame".into(),
            });
        }
        // A lost acknowledgement or a restart can deliver an already durable prefix again.
        // WAL sequence numbers are contiguous and start at one. Comparing encoded frames
        // includes their timestamps, which the chained hashes do not commit to.
        let first_seq = recs[0].seq;
        let history = first_seq
            .checked_sub(1)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| st.records.get(offset..))
            .ok_or_else(|| WdbxError::ReplicationRejected {
                seq: first_seq,
                detail: "batch starts outside the local WAL or its next sequence".into(),
            })?;
        let overlap = history.len().min(recs.len());
        for (stored, received) in history.iter().zip(frames) {
            if crate::wal::encode_frame(stored)? != *received {
                return Err(WdbxError::ReplicationRejected {
                    seq: stored.seq,
                    detail: "retried frame differs from the durable WAL".into(),
                });
            }
        }
        if overlap == recs.len() {
            return Ok(st.wal.head_seq);
        }
        // Apply in memory first; nothing reaches disk unless every new record applies.
        let mut next = (*self.current.load_full()).clone();
        let first_new = st.records.len();
        let keys_before = st.keys.clone();
        st.records.extend(recs.into_iter().skip(overlap));
        let n = self.options.num_shards;
        let applied: Result<()> = {
            let WriterState { records, keys, .. } = &mut *st;
            records[first_new..]
                .iter()
                .try_for_each(|rec| apply_wal_record_to_snapshot(&mut next, rec, records, keys, n))
        };
        let persisted = applied.and_then(|()| {
            let new: Vec<WalRecord> = st.records[first_new..].to_vec();
            st.wal.append_raw_batch(&new)
        });
        if let Err(e) = persisted {
            let seq = st.records.get(first_new).map(|r| r.seq).unwrap_or(att.seq);
            st.records.truncate(first_new);
            st.keys = keys_before;
            return Err(WdbxError::ReplicationRejected {
                seq,
                detail: e.to_string(),
            });
        }
        st.records_since_ckpt += (st.records.len() - first_new) as u64;
        let head = st.wal.head_seq;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(head)
    }

    /// Sealing-key reconciliation performed by the last `open`.
    pub fn recovery_report(&self) -> &RecoveryReport {
        &self.recovery
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn open_report(&self) -> &WalOpenReport {
        &self.open_report
    }

    /// Lock-free MVCC snapshot read.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.current.load_full()
    }

    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// The most recent checkpoint failure, if the latest checkpoint attempt failed. Checkpoints
    /// only shorten replay on open; the WAL stays the source of truth, so a failed one never fails
    /// the write that triggered it, and the next write past the interval tries again.
    pub fn last_checkpoint_error(&self) -> Option<String> {
        self.checkpoint_error.lock().unwrap().clone()
    }

    pub fn put_blob(&self, media_type: &str, data: &[u8]) -> Result<BlobRef> {
        self.writable()?;
        self.blobs.put(media_type, data)
    }

    pub fn propose_write(
        &self,
        draft: BlockDraft,
        signals: &WriteGateSignals,
    ) -> Result<(WriteGateDecision, Option<WDBXBlock>)> {
        self.writable()?;
        let decision = evaluate_write_gate(&self.options.write_gate, signals);
        if !decision.accepted {
            return Ok((decision, None));
        }
        let blk = self.put_block(draft)?;
        Ok((decision, Some(blk)))
    }

    pub fn put_block(&self, draft: BlockDraft) -> Result<WDBXBlock> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let signer = st.keys.active_signer().clone();
        self.put_block_locked(&mut st, draft, &signer)
    }

    pub fn put_blocks_batch(&self, drafts: Vec<BlockDraft>) -> Result<Vec<WDBXBlock>> {
        self.writable()?;
        if drafts.is_empty() {
            return Ok(Vec::new());
        }
        let mut st = self.writer.lock().unwrap();
        validate_draft_embeddings(&self.current.load(), drafts.iter())?;
        let signer = st.keys.active_signer().clone();
        let base_seq = st.wal.head_seq;

        struct PreparedDraft {
            draft: BlockDraft,
            sorted_parents: Vec<BlockId>,
            ekey: Option<[u8; 32]>,
        }
        struct BuiltBatchItem {
            blk: WDBXBlock,
            ekey: Option<[u8; 32]>,
            wal_entry: (i64, WalKind, Vec<u8>),
        }

        // Sealed blobs and sealing keys of the whole batch become durable together, with one
        // device flush, before the WAL append (see `fsutil::DurableWrites`).
        let mut writes = DurableWrites::new();
        let mut prepared = Vec::with_capacity(drafts.len());
        for mut draft in drafts {
            let mut sorted_parents = draft.parent_hashes.clone();
            sorted_parents.sort_unstable();
            let ekey = if draft.retention == RetentionClass::Encrypted {
                let (key, sealed): ([u8; 32], SealedPayload) =
                    encrypt_with_new_key(draft.text.as_bytes())?;
                let sealed_bytes = to_canonical_bytes(&sealed)?;
                let blob_ref = self
                    .blobs
                    .stage(SEALED_MEDIA_TYPE, sealed_bytes, &mut writes)?;
                draft.observation_refs.push(blob_ref);
                draft.text = "[ENCRYPTED]".into();
                Some(key)
            } else {
                None
            };
            prepared.push(PreparedDraft {
                draft,
                sorted_parents,
                ekey,
            });
        }

        let build_item = |(idx, item): (usize, PreparedDraft)| -> Result<BuiltBatchItem> {
            let seq = base_seq + idx as u64 + 1;
            let blk = build_signed_block(seq, item.draft, item.sorted_parents, &signer)?;
            let payload = WalPayload::PutBlock(Box::new(blk.clone()));
            let bytes = to_canonical_bytes(&payload)?;
            let ts = blk.created_at_utc_ms;
            Ok(BuiltBatchItem {
                blk,
                ekey: item.ekey,
                wal_entry: (ts, WalKind::PutBlock, bytes),
            })
        };

        let built: Vec<BuiltBatchItem> = if prepared.len() >= 64 {
            prepared
                .into_par_iter()
                .enumerate()
                .map(build_item)
                .collect::<Result<Vec<_>>>()?
        } else {
            prepared
                .into_iter()
                .enumerate()
                .map(build_item)
                .collect::<Result<Vec<_>>>()?
        };

        let mut blocks = Vec::with_capacity(built.len());
        let mut ekeys = Vec::new();
        let mut wal_entries = Vec::with_capacity(built.len());
        for item in built {
            if let Some(k) = item.ekey {
                ekeys.push((item.blk.block_id, k));
            }
            blocks.push(item.blk);
            wal_entries.push(item.wal_entry);
        }

        let mut next = (*self.current.load_full()).clone();
        for blk in &blocks {
            next.apply_put(blk.clone())?;
        }

        // Sealing keys and blobs are durable before the blocks that need them become visible.
        for (id, k) in &ekeys {
            st.deks.stage_put(id, k, &mut writes)?;
        }
        writes.commit()?;
        let recs = st.wal.append_batch(wal_entries)?;
        // Cache the keys only once their blocks are logged; a failed append leaves them on disk
        // as orphans, which reopen reconciliation removes.
        st.deks.remember(&ekeys);
        let last_rec = recs.last().expect("non-empty batch produces records");
        next.seq = last_rec.seq;
        next.wal_head_hash = last_rec.hash;
        st.records.extend(recs);
        st.records_since_ckpt += blocks.len() as u64;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(blocks)
    }

    /// Test/benchmark helper allowing signing with an explicit signer (e.g., compromised/revoked key).
    pub fn put_block_signed_with(
        &self,
        draft: BlockDraft,
        signer: &NodeSigner,
    ) -> Result<WDBXBlock> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        self.put_block_locked(&mut st, draft, signer)
    }

    pub fn register_external_key(&self, record: KeyRecord) -> Result<()> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let now_ms = current_unix_ms();
        let payload = WalPayload::KeyEvent {
            record: record.clone(),
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::KeyEvent, bytes)?;
        st.keys.register_external_key(record);
        st.keys.save(&self.dir.join("keys.cbor"))?;
        self.publish_head_locked(&rec);
        st.records.push(rec);
        Ok(())
    }

    pub fn rotate_key(&self, now_ms: i64, reason: Option<String>) -> Result<KeyRecord> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let old_id = st.keys.active_signer().key_id.clone();
        let new_rec = st.keys.rotate(now_ms, reason);
        // Log the outgoing key's updated record (status, validity window) as well as the new key,
        // in one batch, so the full key history lives in the WAL: replicas and rebuilds see the
        // same validity windows as this node.
        let mut entries = Vec::with_capacity(2);
        if let Some(old) = st.keys.get(&old_id).cloned() {
            entries.push((
                now_ms,
                WalKind::KeyEvent,
                to_canonical_bytes(&WalPayload::KeyEvent { record: old })?,
            ));
        }
        entries.push((
            now_ms,
            WalKind::KeyEvent,
            to_canonical_bytes(&WalPayload::KeyEvent {
                record: new_rec.clone(),
            })?,
        ));
        let recs = st.wal.append_batch(entries)?;
        st.keys.save(&self.dir.join("keys.cbor"))?;
        let last = recs.last().expect("at least the new key is logged").clone();
        self.publish_head_locked(&last);
        st.records.extend(recs);
        Ok(new_rec)
    }

    pub fn revoke_key(
        &self,
        key_id: &str,
        now_ms: i64,
        compromised: bool,
        reason: String,
    ) -> Result<()> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        st.keys.revoke(key_id, now_ms, compromised, reason)?;
        let rec_clone = st
            .keys
            .get(key_id)
            .ok_or_else(|| WdbxError::KeyError(format!("missing key {key_id}")))?
            .clone();
        let payload = WalPayload::KeyEvent { record: rec_clone };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::KeyEvent, bytes)?;
        st.keys.save(&self.dir.join("keys.cbor"))?;
        self.publish_head_locked(&rec);
        st.records.push(rec);
        Ok(())
    }

    fn put_block_locked(
        &self,
        st: &mut WriterState,
        mut draft: BlockDraft,
        signer: &NodeSigner,
    ) -> Result<WDBXBlock> {
        validate_draft_embeddings(&self.current.load(), std::iter::once(&draft))?;
        let seq = st.wal.head_seq + 1;
        let mut sorted_parents = draft.parent_hashes.clone();
        sorted_parents.sort_unstable();

        // If RetentionClass::Encrypted, seal plaintext into a content-addressed blob and store sealed ref.
        if draft.retention == RetentionClass::Encrypted {
            let (ekey, sealed): ([u8; 32], SealedPayload) =
                encrypt_with_new_key(draft.text.as_bytes())?;
            let sealed_bytes = to_canonical_bytes(&sealed)?;
            let blob_ref = self.blobs.put(SEALED_MEDIA_TYPE, &sealed_bytes)?;
            draft.observation_refs.push(blob_ref);
            draft.text = "[ENCRYPTED]".into();
            let blk = build_signed_block(seq, draft, sorted_parents, signer)?;
            // The sealing key is durable before the block that needs it becomes visible.
            st.deks.put(&blk.block_id, &ekey)?;
            return self.commit_put_locked(st, blk);
        }

        let blk = build_signed_block(seq, draft, sorted_parents, signer)?;
        self.commit_put_locked(st, blk)
    }

    fn commit_put_locked(&self, st: &mut WriterState, blk: WDBXBlock) -> Result<WDBXBlock> {
        let payload = WalPayload::PutBlock(Box::new(blk.clone()));
        let bytes = to_canonical_bytes(&payload)?;
        let mut next = (*self.current.load_full()).clone();
        next.apply_put(blk.clone())?;

        let rec = st
            .wal
            .append(blk.created_at_utc_ms, WalKind::PutBlock, bytes)?;
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;

        st.records.push(rec);
        st.records_since_ckpt += 1;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(st);
        Ok(blk)
    }

    pub fn decrypt_block_text(&self, blk: &WDBXBlock) -> Result<String> {
        if blk.retention != RetentionClass::Encrypted {
            return Ok(blk.text.clone());
        }
        let key = {
            let mut st = self.writer.lock().unwrap();
            st.deks.get(&blk.block_id)?.ok_or_else(|| {
                WdbxError::Crypto("encryption key destroyed or unavailable".into())
            })?
        };
        let sealed_ref = blk
            .observation_refs
            .iter()
            .rev()
            .find(|r| r.media_type == SEALED_MEDIA_TYPE)
            .ok_or_else(|| WdbxError::NotFound("sealed payload blob ref missing".into()))?;
        let bytes = self.blobs.get_verified(&sealed_ref.sha256)?;
        let sealed: SealedPayload = from_canonical_bytes(&bytes)?;
        let plain = crate::crypto::decrypt_with_key(&key, &sealed)?;
        String::from_utf8(plain).map_err(|e| WdbxError::Crypto(e.to_string()))
    }

    /// Cryptographically erases `block_id`: its sealing key is destroyed durably *before* the
    /// Tombstone is logged, so no crash leaves a recoverable key for an erased block. Works for
    /// blocks hidden by a rewind or delete (looked up in WAL history) and is idempotent.
    pub fn crypto_erase(&self, block_id: BlockId, reason: String) -> Result<WDBXBlock> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let snap = self.current.load_full();
        let orig = match snap.get(&block_id) {
            Some(b) => b.clone(),
            None => latest_put_in_history(&st.records, &block_id)?
                .ok_or_else(|| WdbxError::NotFound(hex::encode(block_id)))?,
        };

        let (tomb_logged, existing) = existing_tombstone(&st.records, &block_id)?;
        if let Some(existing) = existing {
            st.deks.destroy(&block_id)?;
            st.deks.clear_erasing(&block_id)?;
            return Ok(existing);
        }

        st.deks.mark_erasing(&block_id)?;
        st.deks.destroy(&block_id)?;

        let now_ms = current_unix_ms();
        let mut tomb_draft =
            BlockDraft::simple(&orig.collection, format!("[TOMBSTONE: {reason}]"), now_ms);
        tomb_draft.retention = RetentionClass::Tombstone;
        tomb_draft.parent_hashes = vec![block_id];
        tomb_draft.edges = vec![ProvEdge {
            kind: crate::schema::ProvEdgeKind::Redacts,
            target: block_id,
            note: reason.clone(),
            created_at_ms: now_ms,
        }];
        let signer = st.keys.active_signer().clone();
        // A torn earlier attempt may have logged the Tombstone record without its block; then only
        // the block is appended, so history never holds two Tombstones for one erase.
        let mut entries = Vec::with_capacity(2);
        if !tomb_logged {
            entries.push((
                now_ms,
                WalKind::Tombstone,
                to_canonical_bytes(&WalPayload::Tombstone {
                    block_id,
                    reason,
                    ts_ms: now_ms,
                })?,
            ));
        }
        let tomb_seq = st.wal.head_seq + entries.len() as u64 + 1;
        let tomb = build_signed_block(tomb_seq, tomb_draft, vec![block_id], &signer)?;
        entries.push((
            tomb.created_at_utc_ms,
            WalKind::PutBlock,
            to_canonical_bytes(&WalPayload::PutBlock(Box::new(tomb.clone())))?,
        ));

        let mut next = (*snap).clone();
        next.apply_delete(&block_id);
        next.apply_put(tomb.clone())?;

        // One batch: a torn tail is truncated on open, and a retry appends whatever is missing.
        let n = entries.len() as u64;
        let recs = st.wal.append_batch(entries)?;
        let last = recs
            .last()
            .expect("at least the tombstone block is appended");
        next.seq = last.seq;
        next.wal_head_hash = last.hash;
        st.records.extend(recs);
        st.records_since_ckpt += n;
        self.current.store(Arc::new(next));
        st.deks.clear_erasing(&block_id)?;
        self.maybe_checkpoint_locked(&mut st);
        Ok(tomb)
    }

    pub fn delete_block(&self, block_id: BlockId, reason: impl Into<String>) -> Result<u64> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let now_ms = current_unix_ms();
        let payload = WalPayload::DeleteBlock {
            block_id,
            reason: reason.into(),
            ts_ms: now_ms,
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::DeleteBlock, bytes)?;

        let mut next = (*self.current.load_full()).clone();
        next.apply_delete(&block_id);
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;
        let seq = rec.seq;
        st.records.push(rec);
        st.records_since_ckpt += 1;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(seq)
    }

    pub fn add_edge(&self, source_block: BlockId, edge: ProvEdge) -> Result<u64> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        if self.current.load().get(&source_block).is_none() {
            return Err(WdbxError::NotFound(hex::encode(source_block)));
        }
        let now_ms = edge.created_at_ms;
        let payload = WalPayload::EdgeUpdate {
            source_block,
            edge: edge.clone(),
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::EdgeUpdate, bytes)?;

        let mut next = (*self.current.load_full()).clone();
        next.apply_edge(&source_block, edge);
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;
        let seq = rec.seq;
        st.records.push(rec);
        st.records_since_ckpt += 1;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(seq)
    }

    pub fn create_pattern_table(
        &self,
        config: crate::pattern::PatternTableConfig,
    ) -> Result<PatternTableMeta> {
        self.writable()?;
        if config.name.trim().is_empty() {
            return Err(WdbxError::InvalidArgument(
                "pattern table name must be non-empty".into(),
            ));
        }
        if config.capacity == 0 {
            return Err(WdbxError::InvalidArgument(
                "pattern table capacity must be > 0".into(),
            ));
        }
        if config.scope.purpose.trim().is_empty() {
            return Err(WdbxError::InvalidArgument(
                "pattern scope purpose must be non-empty".into(),
            ));
        }

        let mut st = self.writer.lock().unwrap();
        if self
            .current
            .load()
            .pattern_tables
            .contains_key(&config.name)
        {
            return Err(WdbxError::DuplicateTable(config.name));
        }

        let seq = st.wal.head_seq + 1;
        let now_ms = current_unix_ms();
        let signer = st.keys.active_signer().clone();
        let digest = PatternTableMeta::commitment_digest(&config, seq, now_ms)?;
        let sig = signer.sign_digest(&digest).to_vec();
        let meta = PatternTableMeta {
            config,
            created_at_ms: now_ms,
            seq,
            signer_key_id: signer.key_id,
            signature: sig,
        };

        let payload = WalPayload::CreatePatternTable(meta.clone());
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::CreatePatternTable, bytes)?;

        let mut next = (*self.current.load_full()).clone();
        next.apply_create_pattern_table(meta.clone())?;
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;

        st.records.push(rec);
        st.records_since_ckpt += 1;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(meta)
    }

    pub fn insert_pattern(&self, table_name: &str, input: PatternInsert) -> Result<PatternEntry> {
        self.writable()?;
        input.sample.validate()?;
        let exact_digest = compute_exact_digest(&input.sample)?;

        let mut st = self.writer.lock().unwrap();
        let snap = self.current.load_full();
        let table = snap
            .pattern_tables
            .get(table_name)
            .ok_or_else(|| WdbxError::NotFound(format!("pattern table {table_name}")))?;

        if table.exact_digests.contains(&exact_digest) {
            return Err(WdbxError::DuplicatePattern(table_name.to_owned()));
        }
        if table.entries.len() >= table.meta.config.capacity {
            return Err(WdbxError::TableCapacityExceeded {
                table: table_name.to_owned(),
                capacity: table.meta.config.capacity,
            });
        }

        let pattern_id = compute_pattern_auth_id(table.meta.config.class, &input.sample);
        let seq = st.wal.head_seq + 1;
        let entry_id = PatternEntry::commitment_digest(
            &pattern_id,
            &exact_digest,
            seq,
            input.created_at_ms,
            &input.source,
            &input.linked_block_id,
        )?;
        let signer = st.keys.active_signer().clone();
        let sig = signer.sign_digest(&entry_id).to_vec();

        let entry = PatternEntry {
            entry_id,
            pattern_id,
            exact_digest,
            sample: input.sample,
            created_at_ms: input.created_at_ms,
            seq,
            source: input.source,
            linked_block_id: input.linked_block_id,
            signer_key_id: signer.key_id,
            signature: sig,
        };

        let payload = WalPayload::InsertPattern {
            table_name: table_name.to_owned(),
            entry: entry.clone(),
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st
            .wal
            .append(entry.created_at_ms, WalKind::InsertPattern, bytes)?;

        let mut next = (*snap).clone();
        next.apply_insert_pattern(table_name, entry.clone())?;
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;

        st.records.push(rec);
        st.records_since_ckpt += 1;
        self.current.store(Arc::new(next));
        self.maybe_checkpoint_locked(&mut st);
        Ok(entry)
    }

    pub fn query_patterns(&self, query: &PatternQuery) -> Result<PatternQueryResult> {
        if let Some(sample) = &query.sample {
            sample.validate()?;
        }
        let target_digest = query
            .sample
            .as_ref()
            .map(compute_exact_digest)
            .transpose()?;

        let snap = self.snapshot();
        let mut tables_to_scan = Vec::new();
        if let Some(name) = &query.table_name {
            let tbl = snap
                .pattern_tables
                .get(name)
                .ok_or_else(|| WdbxError::NotFound(format!("pattern table {name}")))?;
            tables_to_scan.push(tbl);
        } else {
            tables_to_scan.extend(snap.pattern_tables.values());
        }

        let mut matches = Vec::new();
        let mut excluded = Vec::new();

        for tbl in tables_to_scan {
            if let Err((reason, detail)) = authorize_table(&tbl.meta.config.scope, query) {
                if query.strict_scope && query.table_name.is_some() {
                    return Err(WdbxError::ScopeDenied(detail));
                }
                excluded.push(PatternExclusion {
                    table_name: tbl.meta.config.name.clone(),
                    reason,
                    detail,
                });
                continue;
            }

            let target_pid = query.pattern_id.clone().or_else(|| {
                query
                    .sample
                    .as_ref()
                    .map(|s| compute_pattern_auth_id(tbl.meta.config.class, s))
            });

            for entry in &tbl.entries {
                let (matched, exact_match) = match (&target_pid, &target_digest) {
                    (None, None) => (true, false),
                    (_, Some(dig)) if *dig == entry.exact_digest => (true, true),
                    (Some(pid), _) if pid == &entry.pattern_id => (true, false),
                    _ => (false, false),
                };
                if matched {
                    matches.push(PatternMatch {
                        table_name: tbl.meta.config.name.clone(),
                        table_class: tbl.meta.config.class,
                        entry: entry.clone(),
                        exact_match,
                    });
                }
            }
        }

        Ok(PatternQueryResult {
            matches,
            excluded,
            index_root_hash: snap.index_root_hash(),
        })
    }

    pub fn list_pattern_tables(&self) -> Vec<PatternTableMeta> {
        self.snapshot()
            .pattern_tables
            .values()
            .map(|t| t.meta.clone())
            .collect()
    }

    pub fn get(&self, block_id: &BlockId) -> Option<WDBXBlock> {
        self.current.load().get(block_id).cloned()
    }

    pub fn search_vectors(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>> {
        let snap = self.snapshot();
        parallel_search(&snap, collection, embedder_id, query, metric, k)
    }

    /// Vector search with an explicit [`SearchMode`]. `Exact` is identical to `search_vectors`.
    pub fn search_vectors_with(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
        mode: SearchMode,
    ) -> Result<Vec<IndexHit>> {
        match mode {
            SearchMode::Exact => self.search_vectors(collection, embedder_id, query, metric, k),
            SearchMode::Approx { ef } => self.approx_search(
                &self.snapshot(),
                collection,
                embedder_id,
                query,
                metric,
                k,
                ef,
            ),
        }
    }

    /// Retrieval with an explicit [`SearchMode`] for the semantic candidate stage.
    pub fn retrieve_with(
        &self,
        query: &RetrievalQuery,
        mode: SearchMode,
    ) -> Result<RetrievalResult> {
        let SearchMode::Approx { ef } = mode else {
            return self.retrieve(query);
        };
        let snap = self.snapshot();
        let st = self.writer.lock().unwrap();
        let keys = st.keys.clone();
        drop(st);
        crate::retrieval::retrieve_with_candidates(&snap, &keys, query, |cand_k| {
            self.approx_search(
                &snap,
                &query.collection,
                &query.embedder_id,
                &query.query_vec,
                Metric::Cosine,
                cand_k,
                ef.max(cand_k),
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn approx_search(
        &self,
        snap: &Snapshot,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
        ef: usize,
    ) -> Result<Vec<IndexHit>> {
        self.approx.search(
            snap,
            |after| {
                let st = self.writer.lock().unwrap();
                st.records
                    .iter()
                    .filter(|r| r.seq > after && r.seq <= snap.seq)
                    .cloned()
                    .collect()
            },
            collection,
            embedder_id,
            query,
            metric,
            k,
            ef,
        )
    }

    pub fn retrieve(&self, query: &RetrievalQuery) -> Result<RetrievalResult> {
        let snap = self.snapshot();
        let keys = {
            let st = self.writer.lock().unwrap();
            st.keys.clone()
        };
        run_retrieve(&snap, &keys, query)
    }

    pub fn detect_anomaly(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        sample_k: usize,
        k_sigma: f32,
    ) -> Result<AnomalyReport> {
        let snap = self.snapshot();
        detect_l2_anomaly(&snap, collection, embedder_id, query, sample_k, k_sigma)
    }

    /// Read-only historical replay up to `target_seq`.
    pub fn at(&self, target_seq: u64) -> Result<Snapshot> {
        let st = self.writer.lock().unwrap();
        let head = st.wal.head_seq;
        if target_seq > head {
            return Err(WdbxError::InvalidRewind {
                requested: target_seq,
                head,
            });
        }
        replay_up_to(&st.records, target_seq, self.options.num_shards)
    }

    /// Append-only global rewind: appends a signed `RevertGlobal` WAL record; never truncates history.
    pub fn rewind_to(&self, target_seq: u64, reason: impl Into<String>) -> Result<u64> {
        self.writable()?;
        let mut st = self.writer.lock().unwrap();
        let head = st.wal.head_seq;
        if target_seq > head {
            return Err(WdbxError::InvalidRewind {
                requested: target_seq,
                head,
            });
        }
        let reason = reason.into();
        let now_ms = current_unix_ms();
        let signer = st.keys.active_signer().clone();
        let sig_digest: [u8; 32] = Sha256::digest(to_canonical_bytes(&(
            "revert_global",
            target_seq,
            &reason,
            now_ms,
        ))?)
        .into();
        let sig = signer.sign_digest(&sig_digest).to_vec();

        let payload = WalPayload::RevertGlobal {
            target_seq,
            reason,
            ts_ms: now_ms,
            signer_key_id: signer.key_id,
            signature: sig,
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::RevertGlobal, bytes)?;

        let mut next = replay_up_to(&st.records, target_seq, self.options.num_shards)?;
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;
        let new_seq = rec.seq;
        st.records.push(rec);
        self.current.store(Arc::new(next));
        Ok(new_seq)
    }

    /// Append-only collection-scoped rewind: restores ONLY `collection` to its state at `target_seq`,
    /// preserving `abi.audit` and every other collection.
    pub fn rewind_collection(
        &self,
        collection: impl Into<String>,
        target_seq: u64,
        reason: impl Into<String>,
    ) -> Result<u64> {
        self.writable()?;
        let collection = collection.into();
        let mut st = self.writer.lock().unwrap();
        let head = st.wal.head_seq;
        if target_seq > head {
            return Err(WdbxError::InvalidRewind {
                requested: target_seq,
                head,
            });
        }
        let reason = reason.into();
        let now_ms = current_unix_ms();
        let signer = st.keys.active_signer().clone();
        let sig_digest: [u8; 32] = Sha256::digest(to_canonical_bytes(&(
            "revert_collection",
            &collection,
            target_seq,
            &reason,
            now_ms,
        ))?)
        .into();
        let sig = signer.sign_digest(&sig_digest).to_vec();

        let payload = WalPayload::RevertCollection {
            collection: collection.clone(),
            target_seq,
            reason,
            ts_ms: now_ms,
            signer_key_id: signer.key_id,
            signature: sig,
        };
        let bytes = to_canonical_bytes(&payload)?;
        let rec = st.wal.append(now_ms, WalKind::RevertCollection, bytes)?;

        let mut next = (*self.current.load_full()).clone();
        apply_collection_revert(
            &mut next,
            &st.records,
            &collection,
            target_seq,
            self.options.num_shards,
        )?;
        next.seq = rec.seq;
        next.wal_head_hash = rec.hash;
        let new_seq = rec.seq;
        st.records.push(rec);
        self.current.store(Arc::new(next));
        Ok(new_seq)
    }

    /// Verifies WAL segments on disk, Canonical CBOR block commitments, sorted parent hashes,
    /// Ed25519 signatures, key status at creation time, and snapshot index consistency.
    pub fn verify(&self, range: Option<(u64, u64)>) -> Result<VerifyReport> {
        let mut issues = Vec::new();
        let wal_dir = self.dir.join("wal");

        let wal_records_checked = match verify_wal_segments(&wal_dir)? {
            Ok(cnt) => cnt,
            Err(issue) => {
                issues.push(VerifyIssue {
                    seq: issue.seq.unwrap_or(0),
                    block_id: None,
                    detail: format!(
                        "WAL integrity failure at {}: {}",
                        issue.offset, issue.detail
                    ),
                });
                0
            }
        };

        let st = self.writer.lock().unwrap();
        let mut blocks_checked = 0usize;
        let mut table_classes: BTreeMap<String, ComplexityClass> = BTreeMap::new();
        let mut table_class_history: BTreeMap<u64, BTreeMap<String, ComplexityClass>> =
            BTreeMap::new();
        for rec in &st.records {
            if let Some((_, to)) = range
                && rec.seq > to
            {
                continue;
            }
            let in_range = range.is_none_or(|(from, to)| rec.seq >= from && rec.seq <= to);

            if rec.kind == WalKind::CreatePatternTable {
                match from_canonical_bytes::<WalPayload>(&rec.payload_bytes) {
                    Ok(WalPayload::CreatePatternTable(meta)) => {
                        table_classes.insert(meta.config.name.clone(), meta.config.class);
                        table_class_history.insert(rec.seq, table_classes.clone());
                        if !in_range {
                            continue;
                        }
                        match PatternTableMeta::commitment_digest(
                            &meta.config,
                            meta.seq,
                            meta.created_at_ms,
                        ) {
                            Ok(digest) => {
                                if let Ok(sig_arr) = <[u8; 64]>::try_from(meta.signature.as_slice())
                                {
                                    if let Err(e) = st.keys.verify_block_signature(
                                        &meta.signer_key_id,
                                        meta.created_at_ms,
                                        &digest,
                                        &sig_arr,
                                    ) {
                                        issues.push(VerifyIssue {
                                            seq: rec.seq,
                                            block_id: None,
                                            detail: format!(
                                                "CreatePatternTable signature invalid: {e}"
                                            ),
                                        });
                                    }
                                } else {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: None,
                                        detail: "CreatePatternTable malformed signature".into(),
                                    });
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: None,
                                    detail: format!("CreatePatternTable digest failed: {e}"),
                                });
                            }
                        }
                    }
                    Ok(_) => {
                        if in_range {
                            issues.push(VerifyIssue {
                                seq: rec.seq,
                                block_id: None,
                                detail: "unexpected payload variant for CreatePatternTable".into(),
                            });
                        }
                    }
                    Err(e) => {
                        if in_range {
                            issues.push(VerifyIssue {
                                seq: rec.seq,
                                block_id: None,
                                detail: format!("failed to decode CreatePatternTable payload: {e}"),
                            });
                        }
                    }
                }
                continue;
            } else if rec.kind == WalKind::RevertGlobal {
                match from_canonical_bytes::<WalPayload>(&rec.payload_bytes) {
                    Ok(WalPayload::RevertGlobal {
                        target_seq,
                        reason,
                        ts_ms,
                        signer_key_id,
                        signature,
                    }) => {
                        table_classes = table_class_history
                            .range(..=target_seq)
                            .next_back()
                            .map(|(_, m)| m.clone())
                            .unwrap_or_default();
                        table_class_history.insert(rec.seq, table_classes.clone());
                        if !in_range {
                            continue;
                        }
                        match to_canonical_bytes(&("revert_global", target_seq, &reason, ts_ms)) {
                            Ok(canon) => {
                                let sig_digest: [u8; 32] = Sha256::digest(&canon).into();
                                if let Ok(sig_arr) = <[u8; 64]>::try_from(signature.as_slice()) {
                                    if let Err(e) = st.keys.verify_block_signature(
                                        &signer_key_id,
                                        ts_ms,
                                        &sig_digest,
                                        &sig_arr,
                                    ) {
                                        issues.push(VerifyIssue {
                                            seq: rec.seq,
                                            block_id: None,
                                            detail: format!("RevertGlobal signature invalid: {e}"),
                                        });
                                    }
                                } else {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: None,
                                        detail: "RevertGlobal malformed signature".into(),
                                    });
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: None,
                                    detail: format!("RevertGlobal commitment failed: {e}"),
                                });
                            }
                        }
                    }
                    Ok(_) => {
                        if in_range {
                            issues.push(VerifyIssue {
                                seq: rec.seq,
                                block_id: None,
                                detail: "unexpected payload variant for RevertGlobal".into(),
                            });
                        }
                    }
                    Err(e) => {
                        if in_range {
                            issues.push(VerifyIssue {
                                seq: rec.seq,
                                block_id: None,
                                detail: format!("failed to decode RevertGlobal payload: {e}"),
                            });
                        }
                    }
                }
                continue;
            }

            if !in_range {
                continue;
            }

            if rec.kind == WalKind::PutBlock {
                match from_canonical_bytes::<WalPayload>(&rec.payload_bytes) {
                    Ok(WalPayload::PutBlock(blk)) => {
                        blocks_checked += 1;
                        if let Err(e) = blk.verify_digest() {
                            issues.push(VerifyIssue {
                                seq: rec.seq,
                                block_id: Some(blk.block_id),
                                detail: e.to_string(),
                            });
                            continue;
                        }
                        match blk.signature_array() {
                            Ok(sig) => {
                                match st.keys.check_key_at(
                                    &blk.provenance.signer_key_id,
                                    blk.created_at_utc_ms,
                                ) {
                                    KeyCheckOutcome::Valid => {
                                        if let Err(e) = st.keys.verify_block_signature(
                                            &blk.provenance.signer_key_id,
                                            blk.created_at_utc_ms,
                                            &blk.provenance.payload_hash,
                                            &sig,
                                        ) {
                                            issues.push(VerifyIssue {
                                                seq: rec.seq,
                                                block_id: Some(blk.block_id),
                                                detail: e.to_string(),
                                            });
                                        }
                                    }
                                    other => {
                                        issues.push(VerifyIssue {
                                            seq: rec.seq,
                                            block_id: Some(blk.block_id),
                                            detail: format!(
                                                "key {} check failed: {other:?}",
                                                blk.provenance.signer_key_id
                                            ),
                                        });
                                    }
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: Some(blk.block_id),
                                    detail: e.to_string(),
                                });
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        issues.push(VerifyIssue {
                            seq: rec.seq,
                            block_id: None,
                            detail: format!("failed to decode PutBlock payload: {e}"),
                        });
                    }
                }
            } else if rec.kind == WalKind::RevertCollection {
                match from_canonical_bytes::<WalPayload>(&rec.payload_bytes) {
                    Ok(WalPayload::RevertCollection {
                        collection,
                        target_seq,
                        reason,
                        ts_ms,
                        signer_key_id,
                        signature,
                    }) => {
                        match to_canonical_bytes(&(
                            "revert_collection",
                            &collection,
                            target_seq,
                            &reason,
                            ts_ms,
                        )) {
                            Ok(canon) => {
                                let sig_digest: [u8; 32] = Sha256::digest(&canon).into();
                                if let Ok(sig_arr) = <[u8; 64]>::try_from(signature.as_slice()) {
                                    if let Err(e) = st.keys.verify_block_signature(
                                        &signer_key_id,
                                        ts_ms,
                                        &sig_digest,
                                        &sig_arr,
                                    ) {
                                        issues.push(VerifyIssue {
                                            seq: rec.seq,
                                            block_id: None,
                                            detail: format!(
                                                "RevertCollection signature invalid: {e}"
                                            ),
                                        });
                                    }
                                } else {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: None,
                                        detail: "RevertCollection malformed signature".into(),
                                    });
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: None,
                                    detail: format!("RevertCollection commitment failed: {e}"),
                                });
                            }
                        }
                    }
                    Ok(_) => {
                        issues.push(VerifyIssue {
                            seq: rec.seq,
                            block_id: None,
                            detail: "unexpected payload variant for RevertCollection".into(),
                        });
                    }
                    Err(e) => {
                        issues.push(VerifyIssue {
                            seq: rec.seq,
                            block_id: None,
                            detail: format!("failed to decode RevertCollection payload: {e}"),
                        });
                    }
                }
            } else if rec.kind == WalKind::InsertPattern {
                match from_canonical_bytes::<WalPayload>(&rec.payload_bytes) {
                    Ok(WalPayload::InsertPattern { table_name, entry }) => {
                        match compute_exact_digest(&entry.sample) {
                            Ok(actual_exact) => {
                                if actual_exact != entry.exact_digest {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: Some(entry.entry_id),
                                        detail: "InsertPattern exact_digest mismatch".into(),
                                    });
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: Some(entry.entry_id),
                                    detail: format!("InsertPattern invalid sample: {e}"),
                                });
                            }
                        }
                        if let Some(&class) = table_classes.get(&table_name) {
                            let expected_pid = compute_pattern_auth_id(class, &entry.sample);
                            if expected_pid != entry.pattern_id {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: Some(entry.entry_id),
                                    detail: format!(
                                        "InsertPattern pattern_id mismatch: expected {expected_pid}, found {}",
                                        entry.pattern_id
                                    ),
                                });
                            }
                        }
                        match PatternEntry::commitment_digest(
                            &entry.pattern_id,
                            &entry.exact_digest,
                            entry.seq,
                            entry.created_at_ms,
                            &entry.source,
                            &entry.linked_block_id,
                        ) {
                            Ok(digest) => {
                                if digest != entry.entry_id {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: Some(entry.entry_id),
                                        detail: "InsertPattern entry_id commitment mismatch".into(),
                                    });
                                } else if let Ok(sig_arr) =
                                    <[u8; 64]>::try_from(entry.signature.as_slice())
                                {
                                    if let Err(e) = st.keys.verify_block_signature(
                                        &entry.signer_key_id,
                                        entry.created_at_ms,
                                        &digest,
                                        &sig_arr,
                                    ) {
                                        issues.push(VerifyIssue {
                                            seq: rec.seq,
                                            block_id: Some(entry.entry_id),
                                            detail: format!("InsertPattern signature invalid: {e}"),
                                        });
                                    }
                                } else {
                                    issues.push(VerifyIssue {
                                        seq: rec.seq,
                                        block_id: Some(entry.entry_id),
                                        detail: "InsertPattern malformed signature".into(),
                                    });
                                }
                            }
                            Err(e) => {
                                issues.push(VerifyIssue {
                                    seq: rec.seq,
                                    block_id: Some(entry.entry_id),
                                    detail: format!("InsertPattern digest failed: {e}"),
                                });
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        issues.push(VerifyIssue {
                            seq: rec.seq,
                            block_id: None,
                            detail: format!("failed to decode InsertPattern payload: {e}"),
                        });
                    }
                }
            }
        }

        let snap = self.snapshot();
        for (name, tbl) in &snap.pattern_tables {
            if tbl.entries.len() > tbl.meta.config.capacity {
                issues.push(VerifyIssue {
                    seq: snap.seq,
                    block_id: None,
                    detail: format!("pattern table {name} exceeds capacity"),
                });
            }
            if tbl.exact_digests.len() != tbl.entries.len() {
                issues.push(VerifyIssue {
                    seq: snap.seq,
                    block_id: None,
                    detail: format!("pattern table {name} contains duplicate exact digests"),
                });
            }
        }
        Ok(VerifyReport {
            ok: issues.is_empty(),
            wal_records_checked: wal_records_checked.max(st.records.len()),
            blocks_checked,
            index_root_hash: snap.index_root_hash(),
            issues,
        })
    }

    pub fn stats(&self) -> DbStats {
        let snap = self.snapshot();
        let active_key_id = self
            .writer
            .lock()
            .unwrap()
            .keys
            .active_signer()
            .key_id
            .clone();
        let collections = snap.collection_counts();
        let pattern_tables = snap
            .pattern_tables
            .iter()
            .map(|(k, v)| (k.clone(), v.entries.len()))
            .collect();
        DbStats {
            head_seq: snap.seq,
            wal_head_hash: snap.wal_head_hash,
            index_root_hash: snap.index_root_hash(),
            num_shards: snap.num_shards(),
            total_blocks: snap.total_blocks(),
            total_vectors: snap.total_vectors(),
            collections,
            pattern_tables,
            active_key_id,
            truncated_tail_bytes: self.open_report.truncated_tail_bytes,
        }
    }

    pub fn flush(&self) -> Result<()> {
        let mut st = self.writer.lock().unwrap();
        st.wal.flush()
    }

    pub fn checkpoint_now(&self) -> Result<()> {
        let mut st = self.writer.lock().unwrap();
        let snap = self.snapshot();
        save_checkpoint(&self.dir.join("checkpoints"), &snap)?;
        st.records_since_ckpt = 0;
        Ok(())
    }

    pub fn records_slice(&self, from_seq: u64, to_seq: u64) -> Result<Vec<WalRecord>> {
        let st = self.writer.lock().unwrap();
        Ok(st
            .records
            .iter()
            .filter(|r| r.seq >= from_seq && r.seq <= to_seq)
            .cloned()
            .collect())
    }

    /// Called after a record is durable and its snapshot published. A failure here is recorded in
    /// [`Db::last_checkpoint_error`] instead of returned: the write already happened, and the
    /// counter stays put so the next write retries the checkpoint.
    fn maybe_checkpoint_locked(&self, st: &mut WriterState) {
        if self.options.checkpoint_interval > 0
            && st.records_since_ckpt >= self.options.checkpoint_interval
        {
            let snap = self.snapshot();
            let outcome = save_checkpoint(&self.dir.join("checkpoints"), &snap);
            let mut last = self.checkpoint_error.lock().unwrap();
            match outcome {
                Ok(_) => {
                    st.records_since_ckpt = 0;
                    *last = None;
                }
                Err(e) => *last = Some(e.to_string()),
            }
        }
    }
}

fn validate_draft_embeddings<'a, I>(snap: &Snapshot, drafts: I) -> Result<()>
where
    I: IntoIterator<Item = &'a BlockDraft>,
{
    let mut batch_dims: BTreeMap<(&'a str, &'a str), usize> = BTreeMap::new();
    for draft in drafts {
        if let Some(vec) = &draft.state_summary.reservoir_embedding {
            if vec.is_empty() {
                return Err(WdbxError::InvalidArgument("empty vector".into()));
            }
            if !vec.iter().all(|x| x.is_finite()) {
                return Err(WdbxError::InvalidArgument(
                    "reservoir_embedding must contain only finite values".into(),
                ));
            }
            let embedder = draft
                .state_summary
                .embedder_id
                .as_deref()
                .unwrap_or("default");
            let key = (draft.collection.as_str(), embedder);
            let expected = if let Some(&d) = batch_dims.get(&key) {
                d
            } else if let Some(d) = snap
                .shards
                .iter()
                .find_map(|s| s.index.get_slab(key.0, key.1).map(|slab| slab.dim))
            {
                batch_dims.insert(key, d);
                d
            } else {
                batch_dims.insert(key, vec.len());
                vec.len()
            };
            if vec.len() != expected {
                return Err(WdbxError::DimensionMismatch {
                    expected,
                    actual: vec.len(),
                });
            }
        }
    }
    Ok(())
}

fn build_signed_block(
    seq: u64,
    draft: BlockDraft,
    sorted_parents: Vec<BlockId>,
    signer: &NodeSigner,
) -> Result<WDBXBlock> {
    let mut blk = WDBXBlock {
        block_id: [0u8; 32],
        seq,
        schema_version: SCHEMA_VERSION,
        collection: draft.collection,
        created_at_utc_ms: draft.created_at_utc_ms,
        monotonic_time_range: draft.monotonic_time_range,
        source_node: draft.source_node,
        actor_or_agent: draft.actor_or_agent,
        task_id: draft.task_id,
        task_regime: draft.task_regime,
        state_summary: draft.state_summary,
        observation_refs: draft.observation_refs,
        retrieved_parent_blocks: draft.retrieved_parent_blocks,
        action_sequence: draft.action_sequence,
        predicted_outcome: draft.predicted_outcome,
        observed_outcome: draft.observed_outcome,
        utility: draft.utility,
        uncertainty: draft.uncertainty,
        risk: draft.risk,
        novelty: draft.novelty,
        text: draft.text,
        meta: draft.meta,
        retention: draft.retention,
        provenance: Provenance {
            model_versions: draft.model_versions,
            policy_version: draft.policy_version,
            calibration_versions: draft.calibration_versions,
            safety_policy_hash: draft.safety_policy_hash,
            canonicalization_profile: CANONICAL_PROFILE_ID.to_owned(),
            parent_hashes: sorted_parents,
            edges: draft.edges,
            payload_hash: [0u8; 32],
            signer_key_id: signer.key_id.clone(),
            signature: Vec::new(),
        },
    };
    let (_, digest) = blk.compute_commitment()?;
    let sig = signer.sign_digest(&digest);
    blk.block_id = digest;
    blk.provenance.payload_hash = digest;
    blk.provenance.signature = sig.to_vec();
    Ok(blk)
}

fn replay_up_to(records: &[WalRecord], target_seq: u64, num_shards: usize) -> Result<Snapshot> {
    let mut snap = Snapshot::empty(num_shards);
    let mut dummy_keys = KeyRegistry::in_memory_ephemeral();
    for rec in records {
        if rec.seq > target_seq {
            break;
        }
        apply_wal_record_to_snapshot(&mut snap, rec, records, &mut dummy_keys, num_shards)?;
    }
    Ok(snap)
}

fn apply_collection_revert(
    snap: &mut Snapshot,
    all_records: &[WalRecord],
    collection: &str,
    target_seq: u64,
    num_shards: usize,
) -> Result<()> {
    let past = replay_up_to(all_records, target_seq, num_shards)?;
    let existing_ids = snap.collection_ids(collection);
    for id in existing_ids {
        snap.apply_delete(&id);
    }
    for blk in past.list_collection(collection) {
        snap.apply_put(blk.clone())?;
    }
    Ok(())
}

fn apply_wal_record_to_snapshot(
    snap: &mut Snapshot,
    rec: &WalRecord,
    all_records: &[WalRecord],
    keys: &mut KeyRegistry,
    num_shards: usize,
) -> Result<()> {
    let payload: WalPayload = from_canonical_bytes(&rec.payload_bytes)?;
    match payload {
        WalPayload::PutBlock(blk) => {
            snap.apply_put(*blk)?;
        }
        WalPayload::DeleteBlock { block_id, .. } | WalPayload::Tombstone { block_id, .. } => {
            snap.apply_delete(&block_id);
        }
        WalPayload::EdgeUpdate { source_block, edge } => {
            snap.apply_edge(&source_block, edge);
        }
        WalPayload::RevertGlobal { target_seq, .. } => {
            *snap = replay_up_to(all_records, target_seq, num_shards)?;
        }
        WalPayload::RevertCollection {
            collection,
            target_seq,
            ..
        } => {
            apply_collection_revert(snap, all_records, &collection, target_seq, num_shards)?;
        }
        WalPayload::KeyEvent { record } => {
            keys.register_external_key(record);
        }
        WalPayload::Meta { .. } => {}
        WalPayload::CreatePatternTable(meta) => {
            snap.apply_create_pattern_table(meta)?;
        }
        WalPayload::InsertPattern { table_name, entry } => {
            snap.apply_insert_pattern(&table_name, entry)?;
        }
    }
    snap.seq = rec.seq;
    snap.wal_head_hash = rec.hash;
    Ok(())
}

fn decode_put(rec: &WalRecord) -> Result<Option<WDBXBlock>> {
    if rec.kind != WalKind::PutBlock {
        return Ok(None);
    }
    match from_canonical_bytes::<WalPayload>(&rec.payload_bytes)? {
        WalPayload::PutBlock(b) => Ok(Some(*b)),
        _ => Ok(None),
    }
}

fn latest_put_in_history(records: &[WalRecord], block_id: &BlockId) -> Result<Option<WDBXBlock>> {
    for rec in records.iter().rev() {
        if let Some(b) = decode_put(rec)?
            && &b.block_id == block_id
        {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// Whether a Tombstone record for `block_id` is logged, and the tombstone block of a completed
/// `crypto_erase`, if that reached the WAL too.
fn existing_tombstone(
    records: &[WalRecord],
    block_id: &BlockId,
) -> Result<(bool, Option<WDBXBlock>)> {
    let tombstoned = records.iter().any(|r| {
        r.kind == WalKind::Tombstone
            && matches!(
                from_canonical_bytes::<WalPayload>(&r.payload_bytes),
                Ok(WalPayload::Tombstone { block_id: id, .. }) if &id == block_id
            )
    });
    if !tombstoned {
        return Ok((false, None));
    }
    for rec in records.iter().rev() {
        if let Some(b) = decode_put(rec)?
            && b.retention == RetentionClass::Tombstone
            && b.provenance.parent_hashes.contains(block_id)
        {
            return Ok((true, Some(b)));
        }
    }
    Ok((true, None))
}

/// Reconciles stored DEKs with WAL history after replay: finishes interrupted erasures, drops
/// keys whose block never reached the WAL, and reports live encrypted blocks without a key.
fn reconcile_deks(
    deks: &mut DekStore,
    records: &[WalRecord],
    snap: &Snapshot,
) -> Result<RecoveryReport> {
    let mut report = RecoveryReport::default();
    let tombstoned: std::collections::HashSet<BlockId> = records
        .iter()
        .filter(|r| r.kind == WalKind::Tombstone)
        .filter_map(
            |r| match from_canonical_bytes::<WalPayload>(&r.payload_bytes) {
                Ok(WalPayload::Tombstone { block_id, .. }) => Some(block_id),
                _ => None,
            },
        )
        .collect();

    for id in deks.pending_erasures()? {
        deks.destroy(&id)?;
        if tombstoned.contains(&id) {
            deks.clear_erasing(&id)?;
        } else {
            report.pending_erasures.push(id);
        }
    }

    let stored = deks.list_ids()?;
    if !stored.is_empty() {
        let mut put_ids = std::collections::HashSet::new();
        for rec in records {
            if let Some(b) = decode_put(rec)? {
                put_ids.insert(b.block_id);
            }
        }
        for id in stored {
            if !put_ids.contains(&id) || tombstoned.contains(&id) {
                deks.destroy(&id)?;
                report.orphan_deks_removed += 1;
            }
        }
    }

    for shard in &snap.shards {
        for blk in shard.iter_blocks() {
            if blk.retention == RetentionClass::Encrypted && !deks.contains(&blk.block_id) {
                report.missing_deks.push(blk.block_id);
            }
        }
    }
    report.missing_deks.sort_unstable();
    Ok(report)
}

pub fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_loads_latest_matching_checkpoint_and_replays_wal_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let options = || DbOptions {
            checkpoint_interval: 0,
            ..DbOptions::default()
        };
        let (checkpoint_seq, checkpoint_block, suffix_block, head) = {
            let db = Db::open(dir.path(), options()).unwrap();
            assert_eq!(db.loaded_checkpoint_seq, None);
            db.put_block(BlockDraft::simple("c", "first checkpoint", 1))
                .unwrap();
            db.checkpoint_now().unwrap();

            let checkpoint_block = db
                .put_block(BlockDraft::simple("c", "latest checkpoint", 2))
                .unwrap()
                .block_id;
            db.checkpoint_now().unwrap();
            let checkpoint_seq = db.wal_head().0;
            let suffix_block = db
                .put_block(BlockDraft::simple("c", "WAL suffix", 3))
                .unwrap()
                .block_id;
            (
                checkpoint_seq,
                checkpoint_block,
                suffix_block,
                db.wal_head(),
            )
        };

        let reopened = Db::open(dir.path(), options()).unwrap();
        assert_eq!(reopened.loaded_checkpoint_seq, Some(checkpoint_seq));
        assert_eq!(reopened.wal_head(), head);
        assert!(reopened.get(&checkpoint_block).is_some());
        assert!(reopened.get(&suffix_block).is_some());
        assert_eq!(reopened.stats().total_blocks, 3);
    }
}
