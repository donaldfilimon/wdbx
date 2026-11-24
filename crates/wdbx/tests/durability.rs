//! W1 durability and correctness: single-writer lock, persisted sealing keys, crypto erasure
//! ordering, blob GC and atomic metadata writes.

use sha2::Digest;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use wdbx::dek::DekStore;
use wdbx::{BlockDraft, Db, DbOptions, FsyncPolicy, RecoveryReport, RetentionClass, WdbxError};

fn opts() -> DbOptions {
    DbOptions {
        num_shards: 4,
        fsync_policy: FsyncPolicy::Always,
        checkpoint_interval: 1000,
        ..DbOptions::default()
    }
}

#[test]
fn second_open_of_same_dir_is_refused_while_first_is_alive() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    db.put_block(BlockDraft::simple("c", "one", 1)).unwrap();

    match Db::open(dir.path(), opts()) {
        Err(WdbxError::Locked(_)) => {}
        Err(e) => panic!("expected Locked, got {e}"),
        Ok(_) => panic!("second writer opened a locked store"),
    }

    drop(db);
    let reopened = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(reopened.stats().total_blocks, 1);
}

fn encrypted(text: &str, ts: i64) -> BlockDraft {
    let mut d = BlockDraft::simple("secrets", text, ts);
    d.retention = RetentionClass::Encrypted;
    d
}

fn dek_file(dir: &Path, id: &[u8; 32]) -> PathBuf {
    let h = hex::encode(id);
    dir.join("deks").join(&h[..2]).join(format!("{h}.dek"))
}

#[test]
fn encrypted_block_decrypts_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let blk = {
        let db = Db::open(dir.path(), opts()).unwrap();
        db.put_block(encrypted("survives restart", 10)).unwrap()
    };
    let db = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(db.recovery_report(), &RecoveryReport::default());
    let stored = db.get(&blk.block_id).unwrap();
    assert_eq!(stored.text, "[ENCRYPTED]");
    assert_eq!(db.decrypt_block_text(&stored).unwrap(), "survives restart");
}

#[test]
fn erase_survives_reopen_and_verify_stays_clean() {
    let dir = tempfile::tempdir().unwrap();
    let blk = {
        let db = Db::open(dir.path(), opts()).unwrap();
        let blk = db.put_block(encrypted("erase me", 10)).unwrap();
        let tomb = db
            .crypto_erase(blk.block_id, "user request".into())
            .unwrap();
        assert_eq!(tomb.retention, RetentionClass::Tombstone);
        blk
    };
    assert!(!dek_file(dir.path(), &blk.block_id).exists());
    let db = Db::open(dir.path(), opts()).unwrap();
    assert!(db.decrypt_block_text(&blk).is_err());
    assert!(db.get(&blk.block_id).is_none());
    assert!(db.verify(None).unwrap().ok);
}

#[test]
fn erase_is_idempotent_and_unknown_block_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let blk = db.put_block(encrypted("twice", 10)).unwrap();
    let first = db.crypto_erase(blk.block_id, "a".into()).unwrap();
    let head = db.stats().head_seq;
    let second = db.crypto_erase(blk.block_id, "b".into()).unwrap();
    assert_eq!(first.block_id, second.block_id);
    assert_eq!(db.stats().head_seq, head, "repeat erase appends nothing");
    assert!(matches!(
        db.crypto_erase([7u8; 32], "x".into()),
        Err(WdbxError::NotFound(_))
    ));
}

#[test]
fn rewind_past_erase_restores_block_but_not_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let blk = db.put_block(encrypted("gone for good", 10)).unwrap();
    let before_erase = db.stats().head_seq;
    db.crypto_erase(blk.block_id, "erase".into()).unwrap();
    db.rewind_to(before_erase, "undo erase").unwrap();
    let restored = db
        .get(&blk.block_id)
        .expect("rewind restores the block record");
    assert!(db.decrypt_block_text(&restored).is_err());
}

#[test]
fn erasing_a_block_hidden_by_rewind_destroys_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    db.put_block(BlockDraft::simple("c", "anchor", 1)).unwrap();
    let anchor = db.stats().head_seq;
    let blk = db.put_block(encrypted("hidden", 10)).unwrap();
    db.rewind_to(anchor, "hide it").unwrap();
    assert!(db.get(&blk.block_id).is_none());
    db.crypto_erase(blk.block_id, "erase hidden".into())
        .unwrap();
    assert!(!dek_file(dir.path(), &blk.block_id).exists());
    assert!(db.decrypt_block_text(&blk).is_err());
    assert!(db.verify(None).unwrap().ok);
}

#[test]
fn interrupted_erase_is_finished_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let blk = {
        let db = Db::open(dir.path(), opts()).unwrap();
        db.put_block(encrypted("crash mid-erase", 10)).unwrap()
    };
    // Simulate a crash after the intent marker was written but before the DEK was destroyed.
    let marker = dir
        .path()
        .join("deks")
        .join(format!("{}.erasing", hex::encode(blk.block_id)));
    fs::write(&marker, blk.block_id).unwrap();
    assert!(dek_file(dir.path(), &blk.block_id).exists());

    {
        let db = Db::open(dir.path(), opts()).unwrap();
        assert_eq!(db.recovery_report().pending_erasures, vec![blk.block_id]);
        assert!(!dek_file(dir.path(), &blk.block_id).exists());
        assert!(db.decrypt_block_text(&blk).is_err());
        db.crypto_erase(blk.block_id, "finish".into()).unwrap();
    }
    let db = Db::open(dir.path(), opts()).unwrap();
    assert!(db.recovery_report().pending_erasures.is_empty());
    assert!(!marker.exists());
    assert!(db.get(&blk.block_id).is_none());
}

#[test]
fn orphan_dek_from_crash_before_wal_append_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    drop(Db::open(dir.path(), opts()).unwrap());
    {
        let mut store =
            DekStore::open(&dir.path().join("deks"), &dir.path().join("kek.cbor")).unwrap();
        store.put(&[9u8; 32], &[1u8; 32]).unwrap();
    }
    let db = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(db.recovery_report().orphan_deks_removed, 1);
    assert!(!dek_file(dir.path(), &[9u8; 32]).exists());
}

#[test]
fn wrapped_key_copied_onto_another_block_fails_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = {
        let db = Db::open(dir.path(), opts()).unwrap();
        (
            db.put_block(encrypted("alpha", 10)).unwrap(),
            db.put_block(encrypted("bravo", 11)).unwrap(),
        )
    };
    fs::copy(
        dek_file(dir.path(), &a.block_id),
        dek_file(dir.path(), &b.block_id),
    )
    .unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(db.decrypt_block_text(&a).unwrap(), "alpha");
    assert!(db.decrypt_block_text(&b).is_err());
}

#[cfg(unix)]
#[test]
fn kek_and_key_files_are_owner_only_and_loose_kek_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    {
        let db = Db::open(dir.path(), opts()).unwrap();
        db.put_block(encrypted("perm", 1)).unwrap();
    }
    for f in ["kek.cbor", "keys.cbor"] {
        let mode = fs::metadata(dir.path().join(f))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{f} mode {:o}", mode & 0o777);
    }
    fs::set_permissions(
        dir.path().join("kek.cbor"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    assert!(matches!(
        Db::open(dir.path(), opts()),
        Err(WdbxError::KeyError(_))
    ));
}

#[test]
fn batch_with_mixed_retention_persists_only_sealed_keys() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = {
        let db = Db::open(dir.path(), opts()).unwrap();
        db.put_blocks_batch(vec![
            BlockDraft::simple("c", "plain-1", 1),
            encrypted("sealed-1", 2),
            BlockDraft::simple("c", "plain-2", 3),
            encrypted("sealed-2", 4),
        ])
        .unwrap()
    };
    let db = Db::open(dir.path(), opts()).unwrap();
    let texts: Vec<String> = blocks
        .iter()
        .map(|b| {
            db.decrypt_block_text(&db.get(&b.block_id).unwrap())
                .unwrap()
        })
        .collect();
    assert_eq!(texts, ["plain-1", "sealed-1", "plain-2", "sealed-2"]);
    let stored = DekStore::open(&dir.path().join("deks"), &dir.path().join("kek.cbor"))
        .unwrap()
        .list_ids()
        .unwrap();
    assert_eq!(stored.len(), 2);
}

#[test]
fn sequential_encrypted_put_scales() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let t0 = Instant::now();
    for i in 0..1_000i64 {
        db.put_block(encrypted(&format!("s-{i}"), i)).unwrap();
    }
    let elapsed = t0.elapsed();
    assert_eq!(db.stats().total_blocks, 1_000);
    assert!(
        elapsed.as_secs_f64() < 60.0,
        "1k durable encrypted puts took {elapsed:?} (expected O(1) key persistence)"
    );
}

#[test]
fn blob_gc_keeps_history_and_young_blobs_and_drops_dead_seals() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let blobs = dir.path().join("blobs");
    let path_of = |d: &[u8; 32]| {
        let h = hex::encode(d);
        blobs.join(&h[..2]).join(h)
    };

    db.put_block(BlockDraft::simple("c", "anchor", 1)).unwrap();
    let anchor = db.stats().head_seq;
    let kept = db
        .put_blob("text/plain", b"referenced by a rewound block")
        .unwrap();
    let mut d = BlockDraft::simple("c", "with blob", 2);
    d.observation_refs.push(kept.clone());
    db.put_block(d).unwrap();
    db.rewind_to(anchor, "hide the referencing block").unwrap();

    let sealed_blk = db.put_block(encrypted("to erase", 3)).unwrap();
    let sealed_ref = sealed_blk.observation_refs.last().unwrap().clone();
    db.crypto_erase(sealed_blk.block_id, "erase".into())
        .unwrap();

    let orphan = db.put_blob("text/plain", b"never referenced").unwrap();

    // Young unreferenced blobs survive the default grace period.
    assert_eq!(
        db.gc_blobs(std::time::Duration::from_secs(3600)).unwrap(),
        0
    );
    assert!(path_of(&orphan.sha256).exists());

    let removed = db.gc_blobs(std::time::Duration::ZERO).unwrap();
    assert_eq!(
        removed, 2,
        "orphan upload and erased block's sealed payload"
    );
    assert!(
        path_of(&kept.sha256).exists(),
        "history-referenced blob kept"
    );
    assert!(!path_of(&orphan.sha256).exists());
    assert!(!path_of(&sealed_ref.sha256).exists());
    assert!(db.verify(None).unwrap().ok);
}

#[test]
fn mixed_dimension_batch_is_rejected_without_touching_wal_or_slabs() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let vec_draft = |text: &str, dim: usize, ts: i64| {
        let mut d = BlockDraft::simple("dim_col", text, ts);
        d.state_summary.reservoir_embedding = Some(vec![0.1; dim]);
        d.state_summary.embedder_id = Some("e_mix".into());
        d
    };

    // Inside one batch.
    let err = db
        .put_blocks_batch(vec![vec_draft("a", 384, 1), vec_draft("b", 128, 2)])
        .unwrap_err();
    assert!(matches!(
        err,
        WdbxError::DimensionMismatch {
            expected: 384,
            actual: 128
        }
    ));
    assert_eq!(db.stats().head_seq, 0);
    assert_eq!(db.stats().total_vectors, 0);

    // Against vectors already stored on other shards: write enough 384d blocks to populate every
    // shard, then a batch of 128d drafts must fail wherever they would land.
    let good: Vec<_> = (0..32)
        .map(|i| vec_draft(&format!("g{i}"), 384, 10 + i))
        .collect();
    db.put_blocks_batch(good).unwrap();
    let head = db.stats().head_seq;
    for i in 0..16 {
        let err = db
            .put_blocks_batch(vec![vec_draft(&format!("bad{i}"), 128, 100 + i)])
            .unwrap_err();
        assert!(matches!(err, WdbxError::DimensionMismatch { .. }));
        assert!(matches!(
            db.put_block(vec_draft(&format!("bad-single{i}"), 128, 200 + i)),
            Err(WdbxError::DimensionMismatch { .. })
        ));
    }
    assert_eq!(db.stats().head_seq, head);
    assert_eq!(db.stats().total_vectors, 32);
    assert!(db.verify(None).unwrap().ok);
}

#[test]
fn reuploading_an_old_blob_restarts_its_gc_grace_period() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let r = db.put_blob("text/plain", b"same bytes").unwrap();
    let h = hex::encode(r.sha256);
    let path = dir.path().join("blobs").join(&h[..2]).join(&h);
    let two_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(two_hours_ago)
        .unwrap();
    db.put_blob("text/plain", b"same bytes").unwrap();
    assert_eq!(
        db.gc_blobs(std::time::Duration::from_secs(3600)).unwrap(),
        0
    );
    assert!(path.exists());
}

#[test]
fn retry_after_torn_erase_appends_only_the_missing_tombstone_block() {
    let dir = tempfile::tempdir().unwrap();
    let blk = {
        let db = Db::open(dir.path(), opts()).unwrap();
        let blk = db.put_block(encrypted("torn erase", 10)).unwrap();
        db.crypto_erase(blk.block_id, "first try".into()).unwrap();
        blk
    };
    // Tear the final record (the tombstone block); the Tombstone record before it survives.
    let seg = wdbx::wal::list_segments(&dir.path().join("wal")).unwrap()[0]
        .1
        .clone();
    let bytes = fs::read(&seg).unwrap();
    fs::write(&seg, &bytes[..bytes.len() - 10]).unwrap();

    let db = Db::open(dir.path(), opts()).unwrap();
    let head = db.stats().head_seq;
    let tomb = db.crypto_erase(blk.block_id, "retry".into()).unwrap();
    assert_eq!(
        db.stats().head_seq,
        head + 1,
        "only the tombstone block is appended"
    );
    assert_eq!(tomb.retention, RetentionClass::Tombstone);
    let tombstones = db
        .records_slice(1, db.stats().head_seq)
        .unwrap()
        .iter()
        .filter(|r| r.kind == wdbx::WalKind::Tombstone)
        .count();
    assert_eq!(tombstones, 1);
    assert!(db.verify(None).unwrap().ok);
}

#[test]
fn sealing_keys_are_durable_even_without_wal_fsync() {
    let dir = tempfile::tempdir().unwrap();
    let never = DbOptions {
        fsync_policy: FsyncPolicy::Never,
        ..opts()
    };
    let blk = {
        let db = Db::open(dir.path(), never.clone()).unwrap();
        let blk = db.put_block(encrypted("fast path", 1)).unwrap();
        db.flush().unwrap();
        blk
    };
    let db = Db::open(dir.path(), never).unwrap();
    assert_eq!(db.decrypt_block_text(&blk).unwrap(), "fast path");
}

/// Timing probe for encrypted batch imports (prints, never asserts: the machine is shared).
#[test]
#[ignore]
fn encrypted_batch_import_timing() {
    for policy in [FsyncPolicy::Always, FsyncPolicy::Never] {
        let dir = tempfile::tempdir().unwrap();
        let o = DbOptions {
            fsync_policy: policy,
            ..opts()
        };
        let db = Db::open(dir.path(), o).unwrap();
        let drafts: Vec<_> = (0..200i64)
            .map(|i| encrypted(&format!("m-{i}"), i))
            .collect();
        let t0 = Instant::now();
        db.put_blocks_batch(drafts).unwrap();
        println!("encrypted batch of 200, {policy:?}: {:?}", t0.elapsed());
    }
}

fn flushes_for_encrypted_batch(n: i64, policy: FsyncPolicy) -> u64 {
    let dir = tempfile::tempdir().unwrap();
    let o = DbOptions {
        fsync_policy: policy,
        ..opts()
    };
    let db = Db::open(dir.path(), o).unwrap();
    let drafts: Vec<_> = (0..n).map(|i| encrypted(&format!("b-{i}"), i)).collect();
    let before = wdbx::fsutil::device_flushes_on_this_thread();
    db.put_blocks_batch(drafts).unwrap();
    wdbx::fsutil::device_flushes_on_this_thread() - before
}

#[test]
fn encrypted_batch_device_flushes_do_not_grow_with_batch_size() {
    let small = flushes_for_encrypted_batch(4, FsyncPolicy::Never);
    let large = flushes_for_encrypted_batch(80, FsyncPolicy::Never);
    if cfg!(target_vendor = "apple") {
        // One F_FULLFSYNC for all sealed blobs and keys, whatever the batch size.
        assert_eq!(small, 1);
        assert_eq!(large, 1);
    } else {
        // fsync is already a full flush elsewhere: every file and directory is synced.
        assert!(large > small && small > 0, "small={small} large={large}");
    }
    // The single-block path stays strictly synced per block.
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let before = wdbx::fsutil::device_flushes_on_this_thread();
    for i in 0..4 {
        db.put_block(encrypted(&format!("s-{i}"), i)).unwrap();
    }
    assert!(wdbx::fsutil::device_flushes_on_this_thread() - before >= 4 * 4);
}

#[test]
fn encrypted_batch_without_wal_fsync_decrypts_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let never = DbOptions {
        fsync_policy: FsyncPolicy::Never,
        ..opts()
    };
    let blocks = {
        let db = Db::open(dir.path(), never.clone()).unwrap();
        let drafts: Vec<_> = (0..70i64)
            .map(|i| encrypted(&format!("bulk-{i}"), i))
            .collect();
        let blocks = db.put_blocks_batch(drafts).unwrap();
        db.flush().unwrap();
        blocks
    };
    let db = Db::open(dir.path(), never).unwrap();
    assert_eq!(db.recovery_report(), &RecoveryReport::default());
    for (i, blk) in blocks.iter().enumerate() {
        assert_eq!(db.decrypt_block_text(blk).unwrap(), format!("bulk-{i}"));
    }
    assert!(db.verify(None).unwrap().issues.is_empty());
}

#[test]
fn staged_keys_and_blobs_without_a_wal_record_are_cleaned_on_reopen() {
    // A crash after the batch's keys and blobs were committed but before its WAL append.
    let dir = tempfile::tempdir().unwrap();
    drop(Db::open(dir.path(), opts()).unwrap());
    let ids = [[7u8; 32], [8u8; 32], [9u8; 32]];
    {
        let store = DekStore::open(&dir.path().join("deks"), &dir.path().join("kek.cbor")).unwrap();
        let blobs = wdbx::blobs::BlobStore::open(dir.path().join("blobs")).unwrap();
        let mut writes = wdbx::fsutil::DurableWrites::new();
        for id in &ids {
            store.stage_put(id, &[1u8; 32], &mut writes).unwrap();
            blobs
                .stage("application/x-test", id.to_vec(), &mut writes)
                .unwrap();
        }
        writes.commit().unwrap();
    }
    let db = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(db.recovery_report().orphan_deks_removed, ids.len());
    for id in &ids {
        assert!(!dek_file(dir.path(), id).exists());
    }
    assert_eq!(db.stats().total_blocks, 0);
    // Orphan blobs stay until GC's age floor passes.
    let blobs = wdbx::blobs::BlobStore::open(dir.path().join("blobs")).unwrap();
    for id in &ids {
        let digest: [u8; 32] = sha2::Sha256::digest(id).into();
        assert_eq!(blobs.get_verified(&digest).unwrap(), id.to_vec());
    }
}

#[test]
fn torn_blob_at_a_staged_address_is_rewritten_on_commit() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = wdbx::blobs::BlobStore::open(dir.path().join("blobs")).unwrap();
    let r = blobs.put("text/plain", b"staged payload").unwrap();
    let hex_id = hex::encode(r.sha256);
    let path = dir.path().join("blobs").join(&hex_id[..2]).join(&hex_id);
    fs::write(&path, b"torn").unwrap();
    let mut writes = wdbx::fsutil::DurableWrites::new();
    blobs
        .stage("text/plain", b"staged payload".to_vec(), &mut writes)
        .unwrap();
    assert!(!writes.is_empty());
    writes.commit().unwrap();
    assert_eq!(blobs.get_verified(&r.sha256).unwrap(), b"staged payload");
}

#[test]
fn torn_blob_at_its_address_is_rewritten_on_put() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = wdbx::blobs::BlobStore::open(dir.path().join("blobs")).unwrap();
    let r = blobs.put("text/plain", b"intact payload").unwrap();
    let hex_id = hex::encode(r.sha256);
    let path = dir.path().join("blobs").join(&hex_id[..2]).join(&hex_id);
    fs::write(&path, b"torn").unwrap();
    blobs.put("text/plain", b"intact payload").unwrap();
    assert_eq!(blobs.get_verified(&r.sha256).unwrap(), b"intact payload");
}

/// A checkpoint is an optimisation: the WAL record is already durable and the snapshot is
/// published when it runs, so a failed checkpoint must not turn a committed write into an error
/// (a caller retrying it would write the block twice).
#[test]
fn failed_checkpoint_does_not_fail_a_committed_write() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(
        dir.path(),
        DbOptions {
            checkpoint_interval: 1,
            ..opts()
        },
    )
    .unwrap();
    let ckpt = dir.path().join("checkpoints");
    if ckpt.exists() {
        fs::remove_dir_all(&ckpt).unwrap();
    }
    fs::write(&ckpt, b"not a directory").unwrap();

    let blk = db
        .put_block(BlockDraft::simple("c", "kept", 1))
        .expect("the write committed; the checkpoint failure is not the caller's error");

    assert_eq!(db.get(&blk.block_id).unwrap().text, "kept");
    assert_eq!(db.stats().head_seq, blk.seq);
    assert!(db.last_checkpoint_error().is_some(), "failure is reported");
    drop(db);
    fs::remove_file(&ckpt).unwrap(); // the operator clears the cause
    let reopened = Db::open(dir.path(), opts()).unwrap();
    assert_eq!(
        reopened.stats().total_blocks,
        1,
        "exactly one block after reopen"
    );
}

#[test]
fn blob_gc_collects_old_temp_files_left_by_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts()).unwrap();
    let kept = db.put_blob("text/plain", b"kept").unwrap();
    let prefix = dir.path().join("blobs").join("ab");
    fs::create_dir_all(&prefix).unwrap();
    let stale = prefix.join(format!("{}.tmp", "ab".repeat(32)));
    let fresh = prefix.join(format!("{}.tmp", "ac".repeat(32)));
    for p in [&stale, &fresh] {
        fs::write(p, b"torn partial write").unwrap();
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();

    db.gc_blobs(std::time::Duration::from_secs(3600)).unwrap();

    assert!(!stale.exists(), "an old crash leftover is collected");
    assert!(
        fresh.exists(),
        "a young temp file may be a write in progress"
    );
    assert!(
        db.blobs().get_verified(&kept.sha256).is_ok(),
        "a young unreferenced blob stays"
    );
}

/// A checkpoint only shortens replay: it must describe this store's own WAL. One whose
/// `wal_head_hash` does not match the WAL record at its seq (copied from another store, or
/// surviving a crash that lost the WAL tail it described) must be ignored, not loaded.
#[test]
fn checkpoint_from_a_different_history_is_not_loaded() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let no_auto = || DbOptions {
        checkpoint_interval: 0,
        ..opts()
    };
    let (b_ids, b_head) = {
        let db_a = Db::open(a.path(), no_auto()).unwrap();
        let db_b = Db::open(b.path(), no_auto()).unwrap();
        for i in 0..5 {
            db_a.put_block(BlockDraft::simple("c", format!("a-{i}"), i))
                .unwrap();
        }
        let ids: Vec<_> = (0..5)
            .map(|i| {
                db_b.put_block(BlockDraft::simple("c", format!("b-{i}"), i))
                    .unwrap()
                    .block_id
            })
            .collect();
        db_a.checkpoint_now().unwrap();
        (ids, db_b.wal_head())
    };
    let ckpt_b = b.path().join("checkpoints");
    fs::create_dir_all(&ckpt_b).unwrap();
    for entry in fs::read_dir(a.path().join("checkpoints")).unwrap() {
        let p = entry.unwrap().path();
        fs::copy(&p, ckpt_b.join(p.file_name().unwrap())).unwrap();
    }

    let db_b = Db::open(b.path(), no_auto()).unwrap();

    assert_eq!(db_b.wal_head(), b_head, "head comes from B's own WAL");
    assert_eq!(db_b.stats().wal_head_hash, b_head.1);
    for id in &b_ids {
        assert!(db_b.get(id).is_some(), "B's block is visible");
    }
    assert_eq!(db_b.stats().total_blocks, 5, "no blocks from A");
    assert!(db_b.verify(None).unwrap().ok);
}
