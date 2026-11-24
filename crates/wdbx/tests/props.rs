//! W2 property tests: canonical CBOR, WAL reopen and torn-tail recovery, historical replay and
//! retrieval exclusion invariants. The exhaustive power-loss sweep is `#[ignore]`; run it with
//! `cargo test -p wdbx --release --test props -- --ignored`.

use proptest::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use wdbx::Metric;
use wdbx::cbor::validate_canonical_cbor;
use wdbx::wal::{list_segments, verify_wal_segments};
use wdbx::{
    BlockDraft, BlockId, Db, DbOptions, FsyncPolicy, NodeSigner, ProvEdge, ProvEdgeKind,
    RetrievalQuery, SearchMode, WalPayload, from_canonical_bytes, to_canonical_bytes,
};

fn opts(shards: usize) -> DbOptions {
    DbOptions {
        num_shards: shards,
        fsync_policy: FsyncPolicy::Never,
        checkpoint_interval: 7,
        ..DbOptions::default()
    }
}

// ---------------------------------------------------------------- canonical CBOR

fn finite_f64() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>().prop_filter("finite", |f| f.is_finite()),
        Just(-0.0),
        Just(0.0),
    ]
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Rec {
    n: i64,
    f: f64,
    b: Vec<u8>,
    t: bool,
    s: String,
}

fn rec() -> impl Strategy<Value = Rec> {
    (
        any::<i64>(),
        finite_f64(),
        proptest::collection::vec(any::<u8>(), 0..16),
        any::<bool>(),
        ".{0,8}",
    )
        .prop_map(|(n, f, b, t, s)| Rec { n, f, b, t, s })
}

fn normalize(mut r: Rec) -> Rec {
    if r.f == 0.0 {
        r.f = 0.0;
    }
    r
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn cbor_roundtrip_is_identity_up_to_negative_zero(m in proptest::collection::btree_map(".{0,6}", rec(), 0..8)) {
        let bytes = to_canonical_bytes(&m).unwrap();
        let back: BTreeMap<String, Rec> = from_canonical_bytes(&bytes).unwrap();
        let want: BTreeMap<String, Rec> = m.into_iter().map(|(k, v)| (k, normalize(v))).collect();
        prop_assert_eq!(&back, &want);
        // Re-encoding the decoded value is byte-identical (a fixed point).
        prop_assert_eq!(to_canonical_bytes(&back).unwrap(), bytes);
    }

    #[test]
    fn cbor_bytes_do_not_depend_on_map_insertion_order(
        entries in proptest::collection::btree_map(".{0,6}", any::<i64>(), 0..12),
        seed in any::<u64>(),
    ) {
        let mut shuffled: Vec<(String, i64)> = entries.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let mut x = seed | 1;
        for i in (1..shuffled.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            shuffled.swap(i, (x % (i as u64 + 1)) as usize);
        }
        let hashed: HashMap<String, i64> = shuffled.into_iter().collect();
        prop_assert_eq!(to_canonical_bytes(&entries).unwrap(), to_canonical_bytes(&hashed).unwrap());
    }

    #[test]
    fn non_finite_floats_are_rejected(bits in any::<u64>()) {
        let f = f64::from_bits(bits);
        let res = to_canonical_bytes(&f);
        prop_assert_eq!(res.is_ok(), f.is_finite());
    }

    #[test]
    fn arbitrary_bytes_never_panic_the_decoders(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = validate_canonical_cbor(&bytes);
        let _ = from_canonical_bytes::<WalPayload>(&bytes);
        let _ = from_canonical_bytes::<wdbx::WDBXBlock>(&bytes);
    }
}

// ---------------------------------------------------------------- store operations

#[derive(Debug, Clone)]
enum Op {
    Put { coll: u8, v: [i8; 4] },
    Delete { pick: u16 },
    Edge { pick: u16 },
    RewindCollection { coll: u8, back: u16 },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0u8..3, any::<[i8; 4]>()).prop_map(|(coll, v)| Op::Put { coll, v }),
        1 => any::<u16>().prop_map(|pick| Op::Delete { pick }),
        1 => any::<u16>().prop_map(|pick| Op::Edge { pick }),
        1 => (0u8..3, any::<u16>()).prop_map(|(coll, back)| Op::RewindCollection { coll, back }),
    ]
}

#[derive(Debug, Clone, PartialEq)]
struct Observed {
    seq: u64,
    root: [u8; 32],
    blocks: usize,
    vectors: usize,
}

fn observe(db: &Db) -> Observed {
    let s = db.stats();
    Observed {
        seq: s.head_seq,
        root: s.index_root_hash,
        blocks: s.total_blocks,
        vectors: s.total_vectors,
    }
}

/// Applies `ops`, returning the state observed after every WAL append, keyed by head seq.
fn run_ops(db: &Db, ops: &[Op]) -> BTreeMap<u64, Observed> {
    let mut seen = BTreeMap::new();
    seen.insert(0, observe(db));
    let mut ids: Vec<BlockId> = Vec::new();
    for (i, o) in ops.iter().enumerate() {
        match o {
            Op::Put { coll, v } => {
                let mut d =
                    BlockDraft::simple(format!("c{coll}"), format!("t{i}"), 1_000 + i as i64);
                let mut e: Vec<f32> = v.iter().map(|x| *x as f32 / 16.0).collect();
                e[0] += 0.5; // never the zero vector
                d.state_summary.reservoir_embedding = Some(e);
                d.state_summary.embedder_id = Some("e".into());
                ids.push(db.put_block(d).unwrap().block_id);
            }
            Op::Delete { pick } if !ids.is_empty() => {
                let id = ids[*pick as usize % ids.len()];
                db.delete_block(id, "prop").unwrap();
            }
            Op::Edge { pick } if !ids.is_empty() => {
                let id = ids[*pick as usize % ids.len()];
                let edge = ProvEdge {
                    kind: ProvEdgeKind::Validates,
                    target: id,
                    note: "prop".into(),
                    created_at_ms: 5_000 + i as i64,
                };
                // The source may have been deleted; an edge on a missing source is NotFound.
                let _ = db.add_edge(id, edge);
            }
            Op::RewindCollection { coll, back } => {
                let head = db.stats().head_seq;
                let target = head.saturating_sub(*back as u64 % (head + 1));
                db.rewind_collection(format!("c{coll}"), target, "prop")
                    .unwrap();
            }
            _ => {}
        }
        let o = observe(db);
        seen.insert(o.seq, o);
    }
    seen
}

fn last_segment(dir: &Path) -> std::path::PathBuf {
    list_segments(&dir.join("wal"))
        .unwrap()
        .last()
        .unwrap()
        .1
        .clone()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn reopen_reproduces_the_exact_state(ops in proptest::collection::vec(op(), 1..40), shards in 1usize..5) {
        let dir = tempfile::tempdir().unwrap();
        let before = {
            let db = Db::open(dir.path(), opts(shards)).unwrap();
            run_ops(&db, &ops);
            db.flush().unwrap();
            observe(&db)
        };
        let db = Db::open(dir.path(), opts(shards)).unwrap();
        prop_assert_eq!(observe(&db), before);
        prop_assert!(db.verify(None).unwrap().ok);
    }

    #[test]
    fn historical_snapshots_match_what_was_live_at_that_seq(ops in proptest::collection::vec(op(), 1..30)) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), opts(3)).unwrap();
        let seen = run_ops(&db, &ops);
        for (seq, live) in &seen {
            let past = db.at(*seq).unwrap();
            prop_assert_eq!(past.index_root_hash(), live.root, "root differs at seq {}", seq);
            prop_assert_eq!(past.total_blocks(), live.blocks, "blocks differ at seq {}", seq);
        }
    }

    #[test]
    fn torn_tail_recovers_to_a_verified_prefix(
        ops in proptest::collection::vec(op(), 2..25),
        cut_frac in 0.0f64..1.0,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let seen = {
            let db = Db::open(dir.path(), opts(2)).unwrap();
            let seen = run_ops(&db, &ops);
            db.flush().unwrap();
            seen
        };
        let seg = last_segment(dir.path());
        let bytes = fs::read(&seg).unwrap();
        let cut = ((bytes.len() as f64) * cut_frac) as usize;
        fs::write(&seg, &bytes[..cut]).unwrap();
        // Checkpoints past the truncated head are ignored by open; remove none, so this also
        // checks that a checkpoint newer than the surviving WAL is not trusted.
        let db = Db::open(dir.path(), opts(2)).unwrap();
        let got = observe(&db);
        let want = seen.get(&got.seq).expect("recovered head is a seq that existed");
        prop_assert_eq!(&got, want);
        prop_assert!(db.verify(None).unwrap().ok);
    }

    #[test]
    fn arbitrary_segment_bytes_never_panic_wal_verification(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
        let dir = tempfile::tempdir().unwrap();
        let wal = dir.path().join("wal");
        fs::create_dir_all(&wal).unwrap();
        fs::write(wal.join("wal-000001.log"), &bytes).unwrap();
        let _ = verify_wal_segments(&wal);
    }

    #[test]
    fn blocks_from_untrusted_keys_never_surface_in_retrieval(
        good in proptest::collection::vec(any::<[i8; 4]>(), 1..12),
        bad in proptest::collection::vec(any::<[i8; 4]>(), 1..6),
        q in any::<[i8; 4]>(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), opts(2)).unwrap();
        let vec_of = |v: &[i8; 4]| {
            let mut e: Vec<f32> = v.iter().map(|x| *x as f32 / 16.0).collect();
            e[0] += 0.5;
            e
        };
        for (i, v) in good.iter().enumerate() {
            let mut d = BlockDraft::simple("mem", format!("good{i}"), 1_000 + i as i64);
            d.state_summary.reservoir_embedding = Some(vec_of(v));
            d.state_summary.embedder_id = Some("e".into());
            db.put_block(d).unwrap();
        }
        let rogue = NodeSigner::generate();
        let mut bad_ids = Vec::new();
        for (i, v) in bad.iter().enumerate() {
            let mut d = BlockDraft::simple("mem", format!("bad{i}"), 2_000 + i as i64);
            d.state_summary.reservoir_embedding = Some(vec_of(v));
            d.state_summary.embedder_id = Some("e".into());
            bad_ids.push(db.put_block_signed_with(d, &rogue).unwrap().block_id);
        }
        let res = db.retrieve(&RetrievalQuery {
            collection: "mem".into(),
            query_vec: vec_of(&q),
            embedder_id: "e".into(),
            current_regime: "Chat".into(),
            active_model_version: "m".into(),
            active_policy_version: "p".into(),
            active_safety_policy_hash: [0u8; 32],
            now_ms: 3_000,
            k: 20,
            candidate_multiplier: 4,
            include_quarantined: true,
            sim_only_baseline: false,
            weights: Default::default(),
        }).unwrap();
        for hit in &res.hits {
            prop_assert!(!bad_ids.contains(&hit.block.block_id), "untrusted block surfaced");
            prop_assert!(hit.breakdown.cryptographic_valid);
        }
    }
}

fn assert_same_topk(exact: &[wdbx::IndexHit], approx: &[wdbx::IndexHit], ctx: &str) {
    assert_eq!(exact.len(), approx.len(), "{ctx}: result sizes differ");
    let e: std::collections::HashSet<_> = exact.iter().map(|h| h.block_id).collect();
    let boundary = exact.last().map(|h| h.score).unwrap_or(0.0);
    for h in approx {
        assert!(
            e.contains(&h.block_id) || (h.score - boundary).abs() < 1e-4,
            "{ctx}: approx returned a block outside the exact top-k"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn approximate_search_tracks_exact_search_through_writes_and_rewinds(
        ops in proptest::collection::vec(op(), 1..45),
        q in any::<[i8; 4]>(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), opts(3)).unwrap();
        let mut qv: Vec<f32> = q.iter().map(|x| *x as f32 / 16.0).collect();
        qv[0] += 0.5;
        // Query after every op so the cache takes the incremental path, not only rebuilds.
        for i in 0..ops.len() {
            run_ops(&db, &ops[i..=i]);
            for metric in [Metric::Cosine, Metric::L2] {
                let exact = db.search_vectors("c0", "e", &qv, metric, 5).unwrap();
                let approx = db
                    .search_vectors_with("c0", "e", &qv, metric, 5, SearchMode::Approx { ef: 64 })
                    .unwrap();
                for h in &approx {
                    let b = db.get(&h.block_id);
                    prop_assert!(b.is_some_and(|b| b.collection == "c0"), "dead or foreign block returned");
                }
                assert_same_topk(&exact, &approx, &format!("op {i} {metric:?}"));
            }
        }
    }
}

/// Exhaustive power-loss sweep: truncate the WAL at every byte offset inside the last few
/// records and require a clean reopen to a state that existed. Slow; run in release.
#[test]
#[ignore]
fn power_loss_sweep_every_byte_of_the_tail() {
    let src = tempfile::tempdir().unwrap();
    let ops: Vec<Op> = (0..40)
        .map(|i| match i % 7 {
            3 => Op::Delete { pick: i },
            5 => Op::Edge { pick: i },
            6 => Op::RewindCollection {
                coll: (i % 3) as u8,
                back: 3,
            },
            _ => Op::Put {
                coll: (i % 3) as u8,
                v: [i as i8, 1, 2, 3],
            },
        })
        .collect();
    let seen = {
        let db = Db::open(src.path(), opts(4)).unwrap();
        let seen = run_ops(&db, &ops);
        db.flush().unwrap();
        seen
    };
    let seg = last_segment(src.path());
    let bytes = fs::read(&seg).unwrap();
    let tail_start = bytes.len().saturating_sub(4 * 700);
    for cut in tail_start..bytes.len() {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(src.path(), dir.path());
        let target = last_segment(dir.path());
        fs::write(&target, &bytes[..cut]).unwrap();
        let db = Db::open(dir.path(), opts(4)).unwrap();
        let got = observe(&db);
        assert_eq!(Some(&got), seen.get(&got.seq), "cut at byte {cut}");
        assert!(
            db.verify(None).unwrap().ok,
            "verify after cut at byte {cut}"
        );
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else if e.file_name() != "wdbx.lock" {
            fs::copy(e.path(), to).unwrap();
        }
    }
}

#[test]
fn approximate_search_hides_deleted_and_rewound_blocks_after_cache_warmup() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts(2)).unwrap();
    let put = |text: &str, v: Vec<f32>| {
        let mut d = BlockDraft::simple("c", text, 1);
        d.state_summary.reservoir_embedding = Some(v);
        d.state_summary.embedder_id = Some("e".into());
        db.put_block(d).unwrap().block_id
    };
    let near = put("near", vec![1.0, 0.0, 0.0]);
    for i in 0..8 {
        put(&format!("far{i}"), vec![0.1 * i as f32, 1.0, 0.5]);
    }
    let mode = SearchMode::Approx { ef: 32 };
    let top = |db: &Db| {
        db.search_vectors_with("c", "e", &[1.0, 0.0, 0.0], Metric::Cosine, 1, mode)
            .unwrap()
    };
    assert_eq!(top(&db)[0].block_id, near, "cache warm, nearest found");

    db.delete_block(near, "gone").unwrap();
    assert_ne!(
        top(&db)[0].block_id,
        near,
        "deleted block must not be returned (incremental path)"
    );

    let anchor = db.stats().head_seq;
    let late = put("late", vec![0.99, 0.01, 0.0]);
    assert_eq!(top(&db)[0].block_id, late, "incremental insert visible");
    db.rewind_collection("c".to_string(), anchor, "undo late")
        .unwrap();
    assert_ne!(
        top(&db)[0].block_id,
        late,
        "rewound block must not be returned (rebuild path)"
    );
}

#[test]
fn oversized_ef_is_clamped_and_cache_eviction_keeps_answers_correct() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts(2)).unwrap();
    // More (collection, embedder) keys than the cache holds, each with one distinctive vector.
    let keys = wdbx::approx::MAX_CACHED_GRAPHS + 6;
    let mut ids = Vec::new();
    for i in 0..keys {
        let mut d = BlockDraft::simple("multi", format!("k{i}"), i as i64);
        d.state_summary.reservoir_embedding = Some(vec![1.0, i as f32, 0.5]);
        d.state_summary.embedder_id = Some(format!("emb{i}"));
        ids.push(db.put_block(d).unwrap().block_id);
    }
    for round in 0..2 {
        for (i, id) in ids.iter().enumerate() {
            let hits = db
                .search_vectors_with(
                    "multi",
                    &format!("emb{i}"),
                    &[1.0, i as f32, 0.5],
                    Metric::L2,
                    1,
                    SearchMode::Approx { ef: usize::MAX },
                )
                .unwrap();
            assert_eq!(hits[0].block_id, *id, "round {round} key {i}");
        }
    }
}

#[test]
fn approximate_search_still_returns_k_hits_after_the_nearest_blocks_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path(), opts(2)).unwrap();
    let ids: Vec<_> = (0..20)
        .map(|i| {
            let mut d = BlockDraft::simple("c", format!("b{i}"), 1);
            let a = i as f32 * 0.07;
            d.state_summary.reservoir_embedding = Some(vec![a.cos(), a.sin(), 0.0]);
            d.state_summary.embedder_id = Some("e".into());
            db.put_block(d).unwrap().block_id
        })
        .collect();
    let mode = SearchMode::Approx { ef: 1 };
    let search = |db: &Db, k| {
        db.search_vectors_with("c", "e", &[1.0, 0.0, 0.0], Metric::Cosine, k, mode)
            .unwrap()
    };
    assert_eq!(search(&db, 1).len(), 1, "cache warm");

    db.delete_block(ids[0], "gone").unwrap();
    db.delete_block(ids[1], "gone").unwrap();

    for k in [1, 3] {
        let hits = search(&db, k);
        assert_eq!(hits.len(), k, "k={k}: 18 live blocks, so {k} hits");
        assert!(
            hits.iter()
                .all(|h| h.block_id != ids[0] && h.block_id != ids[1])
        );
    }
}
