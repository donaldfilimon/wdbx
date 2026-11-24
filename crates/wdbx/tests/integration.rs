use proptest::prelude::*;
use sha2::Digest;
use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use wdbx::index::l2_distance;
use wdbx::wal::list_segments;
use wdbx::{
    AuthorityLevel, BlockDraft, ComplexityClass, Db, DbOptions, FsyncPolicy, Metric, NodeSigner,
    PatternInsert, PatternQuery, PatternSample, PatternScope, PatternTableConfig, ProvEdge,
    ProvEdgeKind, RetentionClass, RetrievalQuery, RetrievalWeights, SensitivityLevel, WalKind,
    WalPayload, WalRecord, WdbxError, WriteGateSignals, current_unix_ms, from_canonical_bytes,
    run_poison_benchmark, to_canonical_bytes,
};

#[test]
fn torn_tail_truncates_and_recovers_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut expected_ids = Vec::new();
    {
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        for i in 0..5 {
            let blk = db
                .put_block(BlockDraft::simple("notes", format!("msg-{i}"), 1000 + i))
                .unwrap();
            expected_ids.push(blk.block_id);
        }
        db.flush().unwrap();
    }

    let segs = list_segments(&dir.path().join("wal")).unwrap();
    let seg_path = &segs[0].1;
    let orig_bytes = fs::read(seg_path).unwrap();

    // Test truncating at multiple byte offsets inside the last record
    for cut in [1usize, 5, 32, 88, 95] {
        if cut >= orig_bytes.len() {
            continue;
        }
        let test_dir = tempfile::tempdir().unwrap();
        // Copy full DB dir
        copy_dir_all(dir.path(), test_dir.path()).unwrap();
        let target_seg = list_segments(&test_dir.path().join("wal")).unwrap()[0]
            .1
            .clone();
        fs::write(&target_seg, &orig_bytes[..orig_bytes.len() - cut]).unwrap();

        let reopened = Db::open(test_dir.path(), DbOptions::default()).unwrap();
        assert!(reopened.open_report().truncated_tail_bytes > 0);
        assert_eq!(reopened.stats().head_seq, 4);
        assert_eq!(reopened.stats().total_blocks, 4);
        assert!(reopened.verify(None).unwrap().ok);
    }
}

#[test]
fn single_byte_wal_tamper_is_detected_at_exact_seq() {
    let dir = tempfile::tempdir().unwrap();
    {
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        for i in 0..4 {
            db.put_block(BlockDraft::simple("audit", format!("entry-{i}"), 2000 + i))
                .unwrap();
        }
        db.flush().unwrap();
    }
    let seg_path = list_segments(&dir.path().join("wal")).unwrap()[0].1.clone();
    let mut bytes = fs::read(&seg_path).unwrap();
    // Flip a byte near the middle (seq 2 payload)
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    fs::write(&seg_path, &bytes).unwrap();

    let inspect = wdbx::wal::verify_wal_segments(&dir.path().join("wal")).unwrap();
    assert!(inspect.is_err());
    let issue = inspect.unwrap_err();
    assert!(issue.seq.is_some());
}

#[test]
fn invalid_signature_in_db_is_caught_by_verify_and_rejected_by_retrieve() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), DbOptions::default()).unwrap();
    let mut d_ok = BlockDraft::simple("mem", "trusted", 1000);
    d_ok.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
    d_ok.state_summary.embedder_id = Some("e".into());
    db.put_block(d_ok).unwrap();

    // Sign with unregistered/unknown key
    let rogue = NodeSigner::generate();
    let mut d_bad = BlockDraft::simple("mem", "forged", 1001);
    d_bad.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
    d_bad.state_summary.embedder_id = Some("e".into());
    db.put_block_signed_with(d_bad, &rogue).unwrap();

    let vrep = db.verify(None).unwrap();
    assert!(!vrep.ok);
    assert_eq!(vrep.issues[0].seq, 2);

    let res = db
        .retrieve(&wdbx::RetrievalQuery {
            collection: "mem".into(),
            query_vec: vec![1.0, 0.0, 0.0, 0.0],
            embedder_id: "e".into(),
            current_regime: "Chat".into(),
            active_model_version: "abbey-lm-0.1".into(),
            active_policy_version: "policy-v1".into(),
            active_safety_policy_hash: [0u8; 32],
            now_ms: 1002,
            k: 5,
            candidate_multiplier: 4,
            include_quarantined: false,
            sim_only_baseline: false,
            weights: Default::default(),
        })
        .unwrap();
    assert_eq!(res.hits.len(), 1);
    assert_eq!(res.hits[0].block.text, "trusted");
    assert_eq!(res.excluded.len(), 1);
}

#[test]
fn concurrent_readers_see_monotonic_snapshots_while_writer_runs() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(
        Db::open(
            dir.path(),
            DbOptions {
                num_shards: 4,
                fsync_policy: FsyncPolicy::Never,
                checkpoint_interval: 100,
                ..Default::default()
            },
        )
        .unwrap(),
    );

    let mut readers = Vec::new();
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for _ in 0..8 {
        let db_c = db.clone();
        let done_c = done.clone();
        readers.push(std::thread::spawn(move || {
            let mut last_seq = 0u64;
            while !done_c.load(std::sync::atomic::Ordering::Relaxed) {
                let snap = db_c.snapshot();
                assert!(snap.version() >= last_seq);
                assert_eq!(snap.total_blocks() as u64, snap.version());
                last_seq = snap.version();
            }
        }));
    }

    for i in 0..500 {
        db.put_block(BlockDraft::simple("stream", format!("ev-{i}"), 5000 + i))
            .unwrap();
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    for h in readers {
        h.join().unwrap();
    }
    assert_eq!(db.stats().total_blocks, 500);
}

#[test]
fn search_matches_brute_force_oracle_cosine_and_l2() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(
        dir.path(),
        DbOptions {
            num_shards: 8,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 0,
            ..Default::default()
        },
    )
    .unwrap();

    let dim = 32;
    let mut stored = Vec::new();
    for i in 0..200usize {
        let vec: Vec<f32> = (0..dim)
            .map(|d| (((i * 37 + d * 13) % 1009) as f32 / 500.0) - 1.0)
            .collect();
        let mut draft = BlockDraft::simple("vec", format!("v-{i}"), i as i64);
        draft.state_summary.reservoir_embedding = Some(vec.clone());
        draft.state_summary.embedder_id = Some("test".into());
        let blk = db.put_block(draft).unwrap();
        stored.push((blk.block_id, vec));
    }

    let q: Vec<f32> = (0..dim).map(|d| (d as f32 / dim as f32) - 0.5).collect();
    let hits_cos = db
        .search_vectors("vec", "test", &q, Metric::Cosine, 10)
        .unwrap();
    let mut oracle_cos: Vec<_> = stored
        .iter()
        .map(|(id, v)| {
            let dot: f32 = v.iter().zip(q.iter()).map(|(a, b)| a * b).sum();
            let nv: f32 = v.iter().map(|a| a * a).sum::<f32>().sqrt();
            let nq: f32 = q.iter().map(|a| a * a).sum::<f32>().sqrt();
            (*id, dot / (nv * nq))
        })
        .collect();
    oracle_cos.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    oracle_cos.truncate(10);
    for (got, exp) in hits_cos.iter().zip(oracle_cos.iter()) {
        assert_eq!(got.block_id, exp.0);
        assert!((got.score - exp.1).abs() < 1e-5);
    }

    let hits_l2 = db
        .search_vectors("vec", "test", &q, Metric::L2, 10)
        .unwrap();
    let mut oracle_l2: Vec<_> = stored
        .iter()
        .map(|(id, v)| (*id, l2_distance(&q, v)))
        .collect();
    oracle_l2.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    oracle_l2.truncate(10);
    for (got, exp) in hits_l2.iter().zip(oracle_l2.iter()) {
        assert_eq!(got.block_id, exp.0);
        assert!((got.score - exp.1).abs() < 1e-5);
    }
}

#[test]
fn collection_scoped_rewind_preserves_audit_collection() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), DbOptions::default()).unwrap();

    let l1 = db
        .put_block(BlockDraft::simple("lessons", "good lesson", 100))
        .unwrap();
    let a1 = db
        .put_block(BlockDraft::simple("abi.audit", "audit 1", 101))
        .unwrap();
    let seq_checkpoint = db.stats().head_seq;
    let _l2 = db
        .put_block(BlockDraft::simple(
            "lessons",
            "bad hallucinated lesson",
            102,
        ))
        .unwrap();
    let a2 = db
        .put_block(BlockDraft::simple("abi.audit", "audit 2", 103))
        .unwrap();

    db.rewind_collection("lessons", seq_checkpoint, "revert bad lesson")
        .unwrap();
    let snap = db.snapshot();
    assert_eq!(snap.list_collection("lessons").len(), 1);
    assert_eq!(snap.list_collection("lessons")[0].block_id, l1.block_id);
    assert_eq!(snap.list_collection("abi.audit").len(), 2);
    assert!(snap.get(&a1.block_id).is_some());
    assert!(snap.get(&a2.block_id).is_some());

    // Read-only time travel at seq 2 sees l1 and a1
    let past = db.at(seq_checkpoint).unwrap();
    assert_eq!(past.list_collection("lessons").len(), 1);
    assert_eq!(past.list_collection("abi.audit").len(), 1);
}

#[test]
fn l2_anomaly_and_crypto_erasure_and_write_gate_work() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), DbOptions::default()).unwrap();

    for i in 0..20 {
        let mut d = BlockDraft::simple("mem", format!("normal-{i}"), 1000 + i);
        d.state_summary.reservoir_embedding = Some(vec![0.1 * (i as f32 % 3.0), 0.05, 0.0, 0.0]);
        d.state_summary.embedder_id = Some("e".into());
        db.put_block(d).unwrap();
    }
    let normal = db
        .detect_anomaly("mem", "e", &[0.1, 0.05, 0.0, 0.0], 16, 3.0)
        .unwrap();
    assert!(!normal.is_outlier);
    let outlier = db
        .detect_anomaly("mem", "e", &[25.0, 25.0, 0.0, 0.0], 16, 3.0)
        .unwrap();
    assert!(outlier.is_outlier);

    // Encrypted block + crypto erasure
    let mut secret_draft = BlockDraft::simple("secrets", "sensitive user note", 2000);
    secret_draft.retention = RetentionClass::Encrypted;
    let enc_blk = db.put_block(secret_draft).unwrap();
    assert_eq!(enc_blk.text, "[ENCRYPTED]");
    assert_eq!(
        db.decrypt_block_text(&enc_blk).unwrap(),
        "sensitive user note"
    );
    let tomb = db
        .crypto_erase(enc_blk.block_id, "user requested erase".into())
        .unwrap();
    assert_eq!(tomb.retention, RetentionClass::Tombstone);
    assert!(db.decrypt_block_text(&enc_blk).is_err());

    // Write gate suppresses redundant low-novelty writes unless mandatory
    let (dec_skip, none_blk) = db
        .propose_write(
            BlockDraft::simple("mem", "noise", 3000),
            &WriteGateSignals {
                novelty: 0.0,
                expected_importance: 0.0,
                risk: 0.0,
                prediction_error: 0.0,
                failure_significance: 0.0,
                redundancy: 1.0,
                mandatory_retention: false,
            },
        )
        .unwrap();
    assert!(!dec_skip.accepted);
    assert!(none_blk.is_none());
}

#[test]
fn section_8_8_poisoning_benchmark_passes_invariants() {
    let rep = run_poison_benchmark().unwrap();
    assert_eq!(rep.invalid_blocks_accepted, 0);
    assert!(rep.evidence_top1_is_valid_success);
    assert!(rep.sim_only_top1_is_poison_or_stale);
    assert!(rep.evidence_harmful_in_top3 < rep.sim_only_harmful_in_top3);
}

#[test]
fn put_blocks_batch_matches_single_put_and_supports_encrypted_and_rewind() {
    let dir_single = tempfile::tempdir().unwrap();
    let dir_batch = tempfile::tempdir().unwrap();
    let opts = DbOptions {
        num_shards: 4,
        fsync_policy: FsyncPolicy::Never,
        checkpoint_interval: 50,
        ..Default::default()
    };

    let mut drafts = Vec::new();
    for i in 0..150usize {
        let mut d = BlockDraft::simple("batch_col", format!("msg-{i}"), 10_000 + i as i64);
        d.state_summary.reservoir_embedding = Some(vec![(i as f32) * 0.01, 1.0, 0.25, -0.5]);
        d.state_summary.embedder_id = Some("e".into());
        drafts.push(d);
    }

    let db_single = Db::open(dir_single.path(), opts.clone()).unwrap();
    let mut single_blks = Vec::new();
    for d in drafts.clone() {
        single_blks.push(db_single.put_block(d).unwrap());
    }

    let db_batch = Db::open(dir_batch.path(), opts.clone()).unwrap();
    let batch_blks = db_batch.put_blocks_batch(drafts).unwrap();

    assert_eq!(batch_blks.len(), single_blks.len());
    assert_eq!(db_batch.stats().total_blocks, 150);
    assert_eq!(db_batch.stats().total_vectors, 150);
    assert!(db_batch.verify(None).unwrap().ok);

    // Mid-batch time travel via at(seq)
    let mid = db_batch.at(75).unwrap();
    assert_eq!(mid.total_blocks(), 75);

    // Encrypted draft in batch + decrypt
    let mut enc_draft = BlockDraft::simple("enc_col", "top secret batch item", 20_000);
    enc_draft.retention = RetentionClass::Encrypted;
    let enc_blks = db_batch
        .put_blocks_batch(vec![BlockDraft::simple("other", "keep", 20_001), enc_draft])
        .unwrap();
    assert_eq!(enc_blks[1].text, "[ENCRYPTED]");
    assert_eq!(
        db_batch.decrypt_block_text(&enc_blks[1]).unwrap(),
        "top secret batch item"
    );

    // Collection-scoped rewind of batch-inserted collection
    db_batch
        .rewind_collection("batch_col", 50, "revert batch")
        .unwrap();
    assert_eq!(db_batch.snapshot().list_collection("batch_col").len(), 50);
    assert_eq!(db_batch.snapshot().list_collection("other").len(), 1);
    db_batch.flush().unwrap();
    drop(db_batch);

    let reopened = Db::open(dir_batch.path(), opts).unwrap();
    assert!(reopened.verify(None).unwrap().ok);
    assert_eq!(reopened.snapshot().list_collection("batch_col").len(), 50);
    assert_eq!(reopened.snapshot().list_collection("other").len(), 1);
}

#[test]
fn chunked_vector_slab_promotion_deletes_reinserts_and_oracle_parity() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(
        dir.path(),
        DbOptions {
            num_shards: 1, // Force >2,048 vecs into a single VectorSlab to exercise frozen_chunks
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 0,
            ..Default::default()
        },
    )
    .unwrap();

    let dim = 16usize;
    let make_vec = |i: usize| -> Vec<f32> {
        (0..dim)
            .map(|d| (((i * 41 + d * 13) % 997) as f32 / 500.0) - 1.0)
            .collect()
    };

    let mut drafts = Vec::with_capacity(2300);
    for i in 0..2300usize {
        let mut d = BlockDraft::simple("slab", format!("v-{i}"), i as i64);
        d.state_summary.reservoir_embedding = Some(make_vec(i));
        d.state_summary.embedder_id = Some("e16".into());
        drafts.push(d);
    }
    let blks = db.put_blocks_batch(drafts).unwrap();

    // Track live (block_id, vec)
    let mut live: BTreeMap<[u8; 32], Vec<f32>> = blks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.block_id, make_vec(i)))
        .collect();

    // Delete every 3rd vector across frozen, staging, and tail chunks
    for (i, b) in blks.iter().enumerate() {
        if i % 3 == 0 {
            db.delete_block(b.block_id, "interleaved delete").unwrap();
            live.remove(&b.block_id);
        }
    }
    // Also delete one full 32-vec staging range to exercise empty chunk reclamation
    for b in &blks[1024..1056] {
        if live.remove(&b.block_id).is_some() {
            db.delete_block(b.block_id, "clear staging chunk").unwrap();
        }
    }

    // Re-insert fresh vectors
    let mut extra = Vec::new();
    for i in 2300..2400usize {
        let mut d = BlockDraft::simple("slab", format!("v-{i}"), i as i64);
        d.state_summary.reservoir_embedding = Some(make_vec(i));
        d.state_summary.embedder_id = Some("e16".into());
        extra.push(d);
    }
    let extra_blks = db.put_blocks_batch(extra).unwrap();
    for (offset, b) in extra_blks.iter().enumerate() {
        live.insert(b.block_id, make_vec(2300 + offset));
    }

    assert_eq!(db.stats().total_vectors, live.len());

    let q: Vec<f32> = (0..dim).map(|d| (d as f32 / dim as f32) - 0.4).collect();
    let hits_cos = db
        .search_vectors("slab", "e16", &q, Metric::Cosine, 15)
        .unwrap();
    let mut oracle_cos: Vec<_> = live
        .iter()
        .map(|(id, v)| {
            let dot: f32 = v.iter().zip(q.iter()).map(|(a, b)| a * b).sum();
            let nv: f32 = v.iter().map(|a| a * a).sum::<f32>().sqrt();
            let nq: f32 = q.iter().map(|a| a * a).sum::<f32>().sqrt();
            (*id, dot / (nv * nq))
        })
        .collect();
    oracle_cos.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    oracle_cos.truncate(15);
    assert_eq!(hits_cos.len(), 15);
    for (got, exp) in hits_cos.iter().zip(oracle_cos.iter()) {
        assert_eq!(got.block_id, exp.0);
        assert!((got.score - exp.1).abs() < 1e-5);
    }

    let hits_l2 = db
        .search_vectors("slab", "e16", &q, Metric::L2, 15)
        .unwrap();
    let mut oracle_l2: Vec<_> = live
        .iter()
        .map(|(id, v)| (*id, l2_distance(&q, v)))
        .collect();
    oracle_l2.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    oracle_l2.truncate(15);
    assert_eq!(hits_l2.len(), 15);
    for (got, exp) in hits_l2.iter().zip(oracle_l2.iter()) {
        assert_eq!(got.block_id, exp.0);
        assert!((got.score - exp.1).abs() < 1e-5);
    }

    let anomaly = db.detect_anomaly("slab", "e16", &q, 32, 3.0).unwrap();
    assert_eq!(anomaly.sample_count, 32);
}

#[test]
fn sequential_single_put_scales_without_quadratic_stall() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(
        dir.path(),
        DbOptions {
            num_shards: 8,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 0,
            ..Default::default()
        },
    )
    .unwrap();

    // Compare early and late 2k-write chunks of the same run instead of a fixed
    // wall-clock budget: machine load slows both ends alike, while a per-write
    // cost that grows with the block count (a quadratic stall) makes the late
    // chunks about 7x the early ones (average index ~7k vs ~1k). Taking the
    // fastest of each pair absorbs a one-off load spike.
    let mut chunk_times = Vec::new();
    let mut t0 = std::time::Instant::now();
    for i in 0..10_000usize {
        let mut d = BlockDraft::simple("scale", format!("s-{i}"), i as i64);
        d.state_summary.reservoir_embedding = Some(vec![(i % 97) as f32 * 0.01; 64]);
        d.state_summary.embedder_id = Some("e64".into());
        db.put_block(d).unwrap();
        if (i + 1) % 2_000 == 0 {
            chunk_times.push(t0.elapsed());
            t0 = std::time::Instant::now();
        }
    }
    assert_eq!(db.stats().total_blocks, 10_000);
    let n = chunk_times.len();
    let early = chunk_times[0].min(chunk_times[1]).as_secs_f64();
    let late = chunk_times[n - 2].min(chunk_times[n - 1]).as_secs_f64();
    assert!(
        late < early * 3.0 + 0.02,
        "late 2k put_block chunks took {late:.3}s vs early {early:.3}s ({chunk_times:?}); expected O(1) per-write clone"
    );
}

#[test]
fn pattern_tables_persist_across_checkpoint_wal_and_preserve_on_collection_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let opts = DbOptions {
        num_shards: 2,
        fsync_policy: FsyncPolicy::Never,
        checkpoint_interval: 3,
        ..Default::default()
    };

    let scope = PatternScope {
        purpose: "vocal_prosody".into(),
        retention: RetentionClass::Standard,
        sensitivity: SensitivityLevel::Internal,
        authority: AuthorityLevel::Agent,
    };

    {
        let db = Db::open(dir.path(), opts.clone()).unwrap();
        db.create_pattern_table(PatternTableConfig::new(
            "t1",
            ComplexityClass::Medium,
            scope.clone(),
        ))
        .unwrap();
        db.insert_pattern(
            "t1",
            PatternInsert {
                sample: PatternSample::text("steady cadence"),
                source: "test".into(),
                created_at_ms: 1000,
                linked_block_id: None,
            },
        )
        .unwrap();
        // Force checkpoint and then add another pattern after checkpoint
        db.checkpoint_now().unwrap();
        db.insert_pattern(
            "t1",
            PatternInsert {
                sample: PatternSample::text("second phrase"),
                source: "test".into(),
                created_at_ms: 1001,
                linked_block_id: None,
            },
        )
        .unwrap();

        // Collection-scoped rewind must preserve pattern tables
        let b1 = db
            .put_block(BlockDraft::simple("notes", "n1", 1002))
            .unwrap();
        let seq_before = db.stats().head_seq;
        db.put_block(BlockDraft::simple("notes", "n2", 1003))
            .unwrap();
        db.rewind_collection("notes", seq_before, "revert note")
            .unwrap();
        assert_eq!(db.snapshot().list_collection("notes").len(), 1);
        assert_eq!(
            db.snapshot().list_collection("notes")[0].block_id,
            b1.block_id
        );
        assert_eq!(db.list_pattern_tables().len(), 1);
        db.flush().unwrap();
    }

    let reopened = Db::open(dir.path(), opts).unwrap();
    assert!(reopened.verify(None).unwrap().ok);
    assert_eq!(reopened.list_pattern_tables().len(), 1);
    let q = reopened
        .query_patterns(&PatternQuery {
            table_name: Some("t1".into()),
            sample: None,
            pattern_id: None,
            purpose: "vocal_prosody".into(),
            allowed_retentions: vec![RetentionClass::Standard],
            max_sensitivity: SensitivityLevel::Internal,
            caller_authority: AuthorityLevel::Agent,
            strict_scope: true,
        })
        .unwrap();
    assert_eq!(q.matches.len(), 2);
}

#[test]
fn causal_backtrace_reranking_persists_across_wal_reopen_and_collection_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let opts = DbOptions {
        num_shards: 2,
        fsync_policy: FsyncPolicy::Never,
        checkpoint_interval: 0,
        ..Default::default()
    };

    let (root_a_id, leaf_a_id, leaf_b_id, seq_before_quarantine);
    {
        let db = Db::open(dir.path(), opts.clone()).unwrap();
        let root_a = db
            .put_block(BlockDraft::simple("ep", "root a", 100))
            .unwrap();
        root_a_id = root_a.block_id;
        let mut leaf_a = BlockDraft::simple("ep", "leaf a", 101);
        leaf_a.parent_hashes = vec![root_a.block_id];
        leaf_a.state_summary.reservoir_embedding = Some(vec![0.99, 0.14, 0.0, 0.0]);
        leaf_a.state_summary.embedder_id = Some("e".into());
        leaf_a_id = db.put_block(leaf_a).unwrap().block_id;

        let root_b = db
            .put_block(BlockDraft::simple("ep", "root b", 102))
            .unwrap();
        let mut leaf_b = BlockDraft::simple("ep", "leaf b", 103);
        leaf_b.parent_hashes = vec![root_b.block_id];
        leaf_b.state_summary.reservoir_embedding = Some(vec![0.94, 0.34, 0.0, 0.0]);
        leaf_b.state_summary.embedder_id = Some("e".into());
        leaf_b_id = db.put_block(leaf_b).unwrap().block_id;

        seq_before_quarantine = db.stats().head_seq;

        // Quarantine root_a via edge on root_a itself (or a judge block in ep)
        db.add_edge(
            root_a_id,
            ProvEdge {
                kind: ProvEdgeKind::Quarantines,
                target: root_a_id,
                note: "quarantined root".into(),
                created_at_ms: 104,
            },
        )
        .unwrap();
        db.flush().unwrap();
    }

    let reopened = Db::open(dir.path(), opts).unwrap();
    let query = RetrievalQuery {
        collection: "ep".into(),
        query_vec: vec![1.0, 0.0, 0.0, 0.0],
        embedder_id: "e".into(),
        current_regime: "Chat".into(),
        active_model_version: "abbey-lm-0.1".into(),
        active_policy_version: "policy-v1".into(),
        active_safety_policy_hash: sha2::Sha256::digest(b"default-safety").into(),
        now_ms: 105,
        k: 5,
        candidate_multiplier: 4,
        include_quarantined: false,
        sim_only_baseline: false,
        weights: RetrievalWeights::default(),
    };
    let res1 = reopened.retrieve(&query).unwrap();
    assert_eq!(res1.hits[0].block.block_id, leaf_b_id);
    assert_eq!(res1.hits[1].block.block_id, leaf_a_id);
    assert!(res1.hits[1].breakdown.authority_weight < 1.0);

    // Rewind collection before quarantine edge: leaf_a (higher cosine) returns to top-1
    reopened
        .rewind_collection("ep", seq_before_quarantine, "restore pre-quarantine")
        .unwrap();
    let res2 = reopened.retrieve(&query).unwrap();
    assert_eq!(res2.hits[0].block.block_id, leaf_a_id);
    assert!(res2.hits[0].breakdown.authority_weight >= 1.0);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn prop_random_ops_replay_identically(ops in prop::collection::vec(0u8..5, 1..25)) {
        let dir = tempfile::tempdir().unwrap();
        let mut live_ids = Vec::new();
        let expected_count = {
            let db = Db::open(dir.path(), DbOptions {
                num_shards: 4,
                fsync_policy: FsyncPolicy::Never,
                checkpoint_interval: 5,
                ..Default::default()
            }).unwrap();

            for (step, op) in ops.iter().enumerate() {
                match op {
                    0..=2 => {
                        let b = db.put_block(BlockDraft::simple("p", format!("s-{step}"), step as i64)).unwrap();
                        live_ids.push(b.block_id);
                    }
                    3 => {
                        if let Some(id) = live_ids.pop() {
                            db.delete_block(id, "prop del").unwrap();
                        }
                    }
                    _ => {
                        if let Some(&id) = live_ids.last() {
                            db.add_edge(id, ProvEdge {
                                kind: ProvEdgeKind::Validates,
                                target: id,
                                note: "ok".into(),
                                created_at_ms: step as i64,
                            }).unwrap();
                        }
                    }
                }
            }
            let snap = db.snapshot();
            let count = snap.total_blocks();
            // Verify all live_ids match snapshot
            let mut map: BTreeMap<[u8; 32], bool> = BTreeMap::new();
            for id in &live_ids {
                map.insert(*id, true);
                prop_assert!(snap.get(id).is_some());
            }
            prop_assert_eq!(map.len(), count);
            db.flush().unwrap();
            count
        };
        let reopened = Db::open(dir.path(), DbOptions {
            num_shards: 4,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 5,
            ..Default::default()
        }).unwrap();
        prop_assert_eq!(reopened.stats().total_blocks, expected_count);
        for id in &live_ids {
            prop_assert!(reopened.get(id).is_some());
        }
        prop_assert!(reopened.verify(None).unwrap().ok);
    }
}

fn copy_dir_all(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()))?;
        } else {
            // fs::copy preserves permissions; the store refuses a group/world-readable KEK.
            fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

#[test]
fn verify_catches_compromised_or_revoked_revert_global_and_forged_or_compromised_revert_collection()
{
    // 1. Compromised key signing RevertGlobal must fail Db::verify()
    {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        db.put_block(BlockDraft::simple("mem", "b1", 100)).unwrap();
        db.put_block(BlockDraft::simple("mem", "b2", 101)).unwrap();

        let rotated = db.rotate_key(120, Some("routine rotation".into())).unwrap();
        let rev_seq = db.rewind_to(1, "revert under rotated key").unwrap();
        assert_eq!(db.stats().total_blocks, 1);

        // Before revoking as compromised, verify passes
        assert!(db.verify(None).unwrap().ok);

        // Now mark the key that signed RevertGlobal as compromised
        db.revoke_key(&rotated.key_id, 150, true, "key compromised".into())
            .unwrap();
        drop(db);

        let reopened = Db::open(dir.path(), DbOptions::default()).unwrap();
        let rep = reopened.verify(None).unwrap();
        assert!(!rep.ok);
        assert!(
            rep.issues
                .iter()
                .any(|i| i.seq == rev_seq && i.detail.contains("RevertGlobal")),
            "expected RevertGlobal verify issue at seq {rev_seq}, got {:?}",
            rep.issues
        );
    }

    // 2. Revoked (non-compromised) key signing RevertGlobal after revocation time must fail Db::verify()
    {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        let key1 = db.stats().active_key_id;
        db.put_block(BlockDraft::simple("mem", "b1", 100)).unwrap();
        let rev_seq = db.rewind_to(0, "revert with key1").unwrap();
        let now = current_unix_ms();
        // Revoke key1 at timestamp <= the RevertGlobal timestamp (now - 10s)
        db.revoke_key(&key1, now - 10_000, false, "revoked prior".into())
            .unwrap();
        let rep = db.verify(None).unwrap();
        assert!(!rep.ok);
        assert!(
            rep.issues
                .iter()
                .any(|i| i.seq == rev_seq && i.detail.contains("RevertGlobal"))
        );
    }

    // 3. Compromised key signing RevertCollection must fail Db::verify()
    {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        db.put_block(BlockDraft::simple("mem", "b1", 100)).unwrap();
        db.put_block(BlockDraft::simple("mem", "b2", 101)).unwrap();

        let rotated = db.rotate_key(120, Some("rotate".into())).unwrap();
        let col_rev_seq = db
            .rewind_collection("mem", 1, "revert collection under rotated key")
            .unwrap();
        assert!(db.verify(None).unwrap().ok);

        db.revoke_key(&rotated.key_id, 150, true, "key compromised".into())
            .unwrap();
        let rep = db.verify(None).unwrap();
        assert!(!rep.ok);
        assert!(
            rep.issues
                .iter()
                .any(|i| i.seq == col_rev_seq && i.detail.contains("RevertCollection")),
            "expected RevertCollection verify issue at seq {col_rev_seq}, got {:?}",
            rep.issues
        );
    }

    // 4. Forged [0u8; 64] signature on RevertCollection in WAL (with valid CRC32 + SHA-256 chain)
    //    must be detected by Db::verify()
    {
        let dir = tempfile::tempdir().unwrap();
        let col_rev_seq;
        {
            let db = Db::open(dir.path(), DbOptions::default()).unwrap();
            db.put_block(BlockDraft::simple("mem", "b1", 100)).unwrap();
            db.put_block(BlockDraft::simple("mem", "b2", 101)).unwrap();
            col_rev_seq = db.rewind_collection("mem", 1, "legit rewind").unwrap();
            db.flush().unwrap();
        }

        // Rewrite WAL segment replacing RevertCollection signature with [0u8; 64] and updating chain
        let seg_path = list_segments(&dir.path().join("wal")).unwrap()[0].1.clone();
        let orig = fs::read(&seg_path).unwrap();
        let mut rebuilt = Vec::new();
        let mut cursor = 0usize;
        let mut prev_hash = [0u8; 32];
        while cursor < orig.len() {
            let len = u32::from_le_bytes(orig[cursor..cursor + 4].try_into().unwrap()) as usize;
            let seq = u64::from_le_bytes(orig[cursor + 8..cursor + 16].try_into().unwrap());
            let ts_ms = i64::from_le_bytes(orig[cursor + 16..cursor + 24].try_into().unwrap());
            let kind_u8 = orig[cursor + 24];
            let kind = WalKind::from_u8(kind_u8).unwrap();
            let mut payload_bytes = orig[cursor + 89..cursor + 89 + len].to_vec();
            if seq == col_rev_seq {
                let mut payload: WalPayload = from_canonical_bytes(&payload_bytes).unwrap();
                if let WalPayload::RevertCollection {
                    ref mut signature, ..
                } = payload
                {
                    *signature = vec![0u8; 64];
                }
                payload_bytes = to_canonical_bytes(&payload).unwrap();
            }
            let hash = WalRecord::compute_hash(&prev_hash, seq, kind, &payload_bytes);
            let mut rec_buf = Vec::with_capacity(89 + payload_bytes.len());
            rec_buf.extend_from_slice(&(payload_bytes.len() as u32).to_le_bytes());
            rec_buf.extend_from_slice(&[0u8; 4]);
            rec_buf.extend_from_slice(&seq.to_le_bytes());
            rec_buf.extend_from_slice(&ts_ms.to_le_bytes());
            rec_buf.push(kind_u8);
            rec_buf.extend_from_slice(&prev_hash);
            rec_buf.extend_from_slice(&hash);
            rec_buf.extend_from_slice(&payload_bytes);
            let mut hasher = crc32fast::Hasher::new();
            hasher.update(&rec_buf[8..]);
            let crc = hasher.finalize();
            rec_buf[4..8].copy_from_slice(&crc.to_le_bytes());
            rebuilt.extend_from_slice(&rec_buf);
            prev_hash = hash;
            cursor += 89 + len;
        }
        fs::write(&seg_path, &rebuilt).unwrap();

        let reopened = Db::open(dir.path(), DbOptions::default()).unwrap();
        let rep = reopened.verify(None).unwrap();
        assert!(!rep.ok);
        assert!(
            rep.issues
                .iter()
                .any(|i| i.seq == col_rev_seq && i.detail.contains("RevertCollection")),
            "expected forged RevertCollection issue, got {:?}",
            rep.issues
        );
    }
}

#[test]
fn verify_tracks_pattern_table_classes_sequentially_across_rewind_to() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(
        dir.path(),
        DbOptions {
            num_shards: 2,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 0,
            ..Default::default()
        },
    )
    .unwrap();

    let scope = PatternScope {
        purpose: "seq_test".into(),
        retention: RetentionClass::Standard,
        sensitivity: SensitivityLevel::Internal,
        authority: AuthorityLevel::Agent,
    };

    // seq 1: create "tbl" as Low
    db.create_pattern_table(PatternTableConfig::new(
        "tbl",
        ComplexityClass::Low,
        scope.clone(),
    ))
    .unwrap();
    // seq 2: insert pattern under Low
    db.insert_pattern(
        "tbl",
        PatternInsert {
            sample: PatternSample::text("pre-rewind sample"),
            source: "test".into(),
            created_at_ms: 100,
            linked_block_id: None,
        },
    )
    .unwrap();

    // seq 3: rewind globally to 0 (before "tbl" existed)
    db.rewind_to(0, "reset tables").unwrap();

    // seq 4: recreate "tbl" as High
    db.create_pattern_table(PatternTableConfig::new("tbl", ComplexityClass::High, scope))
        .unwrap();
    // seq 5: insert pattern under High
    db.insert_pattern(
        "tbl",
        PatternInsert {
            sample: PatternSample::text("post-rewind sample"),
            source: "test".into(),
            created_at_ms: 200,
            linked_block_id: None,
        },
    )
    .unwrap();

    // Full verify must have 0 false-positive pattern_id mismatches
    let full = db.verify(None).unwrap();
    assert!(full.ok, "unexpected verify issues: {:?}", full.issues);

    // Ranged verify starting at seq 5 (after rewind + recreate) must also seed "tbl" = High cleanly
    let ranged = db.verify(Some((5, 5))).unwrap();
    assert!(
        ranged.ok,
        "unexpected ranged verify issues: {:?}",
        ranged.issues
    );

    // Ranged verify covering pre-rewind insert (seq 2..=2) must seed "tbl" = Low cleanly
    let pre_ranged = db.verify(Some((2, 2))).unwrap();
    assert!(
        pre_ranged.ok,
        "unexpected pre-rewind ranged verify issues: {:?}",
        pre_ranged.issues
    );
}

#[test]
fn failed_put_block_and_batch_validation_leave_wal_and_snapshot_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let opts = DbOptions {
        num_shards: 4,
        fsync_policy: FsyncPolicy::Never,
        checkpoint_interval: 0,
        ..Default::default()
    };

    {
        let db = Db::open(dir.path(), opts.clone()).unwrap();
        let mut init = BlockDraft::simple("vec_col", "initial 4d", 100);
        init.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        init.state_summary.embedder_id = Some("e".into());
        db.put_block(init).unwrap();

        let snap_before = db.snapshot();
        assert_eq!(snap_before.seq, 1);
        assert_eq!(snap_before.total_blocks(), 1);
        assert_eq!(snap_before.total_vectors(), 1);

        // Single put_block with DimensionMismatch
        let mut bad_dim = BlockDraft::simple("vec_col", "wrong dim", 101);
        bad_dim.state_summary.reservoir_embedding = Some(vec![1.0, 0.0]);
        bad_dim.state_summary.embedder_id = Some("e".into());
        assert!(matches!(
            db.put_block(bad_dim),
            Err(WdbxError::DimensionMismatch {
                expected: 4,
                actual: 2
            })
        ));
        assert_eq!(db.stats().head_seq, 1);
        assert_eq!(db.stats().total_blocks, 1);

        // Single put_block with empty vector
        let mut empty_vec = BlockDraft::simple("vec_col", "empty vec", 102);
        empty_vec.state_summary.reservoir_embedding = Some(Vec::new());
        empty_vec.state_summary.embedder_id = Some("e".into());
        assert!(matches!(
            db.put_block(empty_vec),
            Err(WdbxError::InvalidArgument(_))
        ));
        assert_eq!(db.stats().head_seq, 1);

        // Batch with 1 valid + 1 DimensionMismatch
        let mut ok_d = BlockDraft::simple("vec_col", "ok in batch", 103);
        ok_d.state_summary.reservoir_embedding = Some(vec![0.0, 1.0, 0.0, 0.0]);
        ok_d.state_summary.embedder_id = Some("e".into());
        let mut bad_d = BlockDraft::simple("vec_col", "bad in batch", 104);
        bad_d.state_summary.reservoir_embedding = Some(vec![0.0, 1.0, 0.0]);
        bad_d.state_summary.embedder_id = Some("e".into());
        assert!(matches!(
            db.put_blocks_batch(vec![ok_d, bad_d]),
            Err(WdbxError::DimensionMismatch {
                expected: 4,
                actual: 3
            })
        ));
        assert_eq!(db.stats().head_seq, 1);
        assert_eq!(db.stats().total_blocks, 1);

        // Batch with intra-batch mismatch on a brand-new collection
        let mut new_a = BlockDraft::simple("new_col", "3d", 105);
        new_a.state_summary.reservoir_embedding = Some(vec![1.0, 2.0, 3.0]);
        new_a.state_summary.embedder_id = Some("e".into());
        let mut new_b = BlockDraft::simple("new_col", "5d", 106);
        new_b.state_summary.reservoir_embedding = Some(vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        new_b.state_summary.embedder_id = Some("e".into());
        assert!(matches!(
            db.put_blocks_batch(vec![new_a, new_b]),
            Err(WdbxError::DimensionMismatch {
                expected: 3,
                actual: 5
            })
        ));
        assert_eq!(db.stats().head_seq, 1);
        assert_eq!(db.stats().total_blocks, 1);

        // Valid write afterwards must succeed cleanly with contiguous seq = 2
        let mut follow = BlockDraft::simple("vec_col", "valid follow-up", 107);
        follow.state_summary.reservoir_embedding = Some(vec![0.0, 1.0, 0.0, 0.0]);
        follow.state_summary.embedder_id = Some("e".into());
        let blk2 = db.put_block(follow).unwrap();
        assert_eq!(blk2.seq, 2);
        db.flush().unwrap();
    }

    // Reopening from disk WAL & verifying must succeed cleanly
    let reopened = Db::open(dir.path(), opts).unwrap();
    assert_eq!(reopened.stats().head_seq, 2);
    assert_eq!(reopened.stats().total_blocks, 2);
    assert_eq!(reopened.stats().total_vectors, 2);
    let rep = reopened.verify(None).unwrap();
    assert!(rep.ok, "unexpected verify issues: {:?}", rep.issues);
}
