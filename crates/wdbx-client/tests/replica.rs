//! W5: single-leader read replica over the real gRPC stream.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use wdbx::replica::{Attestation, ReplicationIdentity};
use wdbx::{
    AuthorityLevel, BlockDraft, ComplexityClass, Db, DbOptions, PatternInsert, PatternSample,
    PatternScope, PatternTableConfig, ProvEdge, ProvEdgeKind, RetentionClass, SensitivityLevel,
    WdbxError,
};
use wdbx_client::WdbxClient;

fn opts() -> DbOptions {
    DbOptions {
        num_shards: 3,
        checkpoint_interval: 9,
        ..DbOptions::default()
    }
}

struct Leader {
    db: Arc<Db>,
    sock: std::path::PathBuf,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

async fn start_leader(dir: &Path) -> Leader {
    let db = Arc::new(Db::open(dir.join("leader"), opts()).unwrap());
    let sock = dir.join("l.sock");
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let srv_db = db.clone();
    let srv_sock = sock.clone();
    let task = tokio::spawn(async move {
        wdbx_server::serve_uds(srv_db, srv_sock, async move {
            let _ = rx.await;
        })
        .await
        .unwrap();
    });
    for _ in 0..100 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Leader {
        db,
        sock,
        stop: Some(tx),
        task: Some(task),
    }
}

impl Leader {
    async fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.task.take().unwrap().await.unwrap();
    }
}

fn spawn_replica(
    replica: Arc<Db>,
    sock: std::path::PathBuf,
) -> (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<wdbx::Result<()>>,
) {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let leader = WdbxClient::connect_uds(&sock).await?;
        wdbx_client::run_replica(replica, &leader, async move {
            let _ = rx.await;
        })
        .await
    });
    (tx, task)
}

async fn wait_converged(leader: &Db, replica: &Db) {
    for _ in 0..500 {
        if replica.stats().head_seq == leader.stats().head_seq {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "replica stuck at {} (leader {})",
        replica.stats().head_seq,
        leader.stats().head_seq
    );
}

fn assert_same_state(leader: &Db, replica: &Db) {
    let (l, r) = (leader.stats(), replica.stats());
    assert_eq!(l.head_seq, r.head_seq);
    assert_eq!(l.wal_head_hash, r.wal_head_hash);
    assert_eq!(l.index_root_hash, r.index_root_hash);
    assert_eq!(l.total_blocks, r.total_blocks);
    assert_eq!(l.collections, r.collections);
    let (lv, rv) = (leader.verify(None).unwrap(), replica.verify(None).unwrap());
    assert_eq!(
        lv.ok, rv.ok,
        "leader issues {:?} replica issues {:?}",
        lv.issues, rv.issues
    );
    assert_eq!(lv.issues, rv.issues);
}

fn wal_bytes(dir: &Path) -> Vec<Vec<u8>> {
    wdbx::wal::list_segments(&dir.join("wal"))
        .unwrap()
        .iter()
        .map(|(_, p)| std::fs::read(p).unwrap())
        .collect()
}

fn vec_draft(coll: &str, text: &str, ts: i64, v: [f32; 3]) -> BlockDraft {
    let mut d = BlockDraft::simple(coll, text, ts);
    d.state_summary.reservoir_embedding = Some(v.to_vec());
    d.state_summary.embedder_id = Some("e".into());
    d
}

/// Exercises every WAL record kind on the leader.
fn mixed_history(db: &Db) {
    let a = db
        .put_block(vec_draft("notes", "a", 1, [1.0, 0.0, 0.0]))
        .unwrap();
    db.put_blocks_batch(
        (0..20)
            .map(|i| vec_draft("notes", &format!("b{i}"), 10 + i, [0.5, i as f32, 0.1]))
            .collect(),
    )
    .unwrap();
    let mut secret = BlockDraft::simple("secrets", "sealed", 50);
    secret.retention = RetentionClass::Encrypted;
    let secret = db.put_block(secret).unwrap();
    db.add_edge(
        a.block_id,
        ProvEdge {
            kind: ProvEdgeKind::Validates,
            target: a.block_id,
            note: "ok".into(),
            created_at_ms: 60,
        },
    )
    .unwrap();
    let anchor = db.stats().head_seq;
    let doomed = db
        .put_block(vec_draft("audit", "doomed", 70, [0.0, 1.0, 0.0]))
        .unwrap();
    db.delete_block(doomed.block_id, "gone").unwrap();
    let old = db.stats().active_key_id;
    db.rotate_key(80, Some("routine".into())).unwrap();
    db.put_block(vec_draft("notes", "after rotation", 90, [0.2, 0.2, 0.2]))
        .unwrap();
    db.revoke_key(&old, 95, false, "retired".into()).unwrap();
    let scope = PatternScope {
        purpose: "replica_test".into(),
        retention: RetentionClass::Standard,
        sensitivity: SensitivityLevel::Internal,
        authority: AuthorityLevel::Agent,
    };
    db.create_pattern_table(PatternTableConfig::new("p", ComplexityClass::Medium, scope))
        .unwrap();
    db.insert_pattern(
        "p",
        PatternInsert {
            sample: PatternSample::text("replicated pattern"),
            source: "test".into(),
            created_at_ms: 100,
            linked_block_id: Some(a.block_id),
        },
    )
    .unwrap();
    db.crypto_erase(secret.block_id, "erase".into()).unwrap();
    db.rewind_collection("audit".to_string(), anchor, "undo audit")
        .unwrap();
    db.put_block(vec_draft("notes", "late", 120, [0.9, 0.1, 0.0]))
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replica_converges_byte_identically_follows_the_tail_and_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let leader = start_leader(dir.path()).await;
    let pin = ReplicationIdentity::load_or_create(leader.db.dir())
        .unwrap()
        .public_key();
    mixed_history(&leader.db);

    let rdir = dir.path().join("replica");
    let replica = Arc::new(Db::open_replica(&rdir, opts(), pin).unwrap());
    let (stop, task) = spawn_replica(replica.clone(), leader.sock.clone());
    wait_converged(&leader.db, &replica).await;
    assert_same_state(&leader.db, &replica);
    assert_eq!(
        wal_bytes(leader.db.dir()),
        wal_bytes(&rdir),
        "WAL segments byte-identical"
    );

    // Live tail.
    for i in 0..30 {
        leader
            .db
            .put_block(vec_draft(
                "notes",
                &format!("tail{i}"),
                200 + i,
                [0.3, 0.3, i as f32],
            ))
            .unwrap();
    }
    wait_converged(&leader.db, &replica).await;
    assert_same_state(&leader.db, &replica);

    // A key event with no later write still reaches the replica (WAL head, not snapshot).
    let rotated = leader.db.rotate_key(250, Some("tail".into())).unwrap();
    wait_converged(&leader.db, &replica).await;
    assert!(
        replica
            .key_records()
            .iter()
            .any(|k| k.key_id == rotated.key_id)
    );
    assert_same_state(&leader.db, &replica);

    // ~8 MB of large records streams in byte-capped batches.
    let big = "x".repeat(200 * 1024);
    leader
        .db
        .put_blocks_batch(
            (0..40)
                .map(|i| BlockDraft::simple("bulk", format!("{i}{big}"), 260 + i))
                .collect(),
        )
        .unwrap();
    wait_converged(&leader.db, &replica).await;
    assert_same_state(&leader.db, &replica);

    // Replicas never accept writes, and never get sealing keys.
    assert!(matches!(
        replica.put_block(BlockDraft::simple("notes", "nope", 1)),
        Err(WdbxError::ReadOnly(_))
    ));
    assert!(matches!(
        replica.rewind_to(1, "nope"),
        Err(WdbxError::ReadOnly(_))
    ));

    // Stop, let the leader move on, restart the replica from disk.
    let _ = stop.send(());
    task.await.unwrap().unwrap();
    drop(replica);
    leader
        .db
        .put_blocks_batch(
            (0..10)
                .map(|i| vec_draft("notes", &format!("gap{i}"), 300 + i, [i as f32, 1.0, 1.0]))
                .collect(),
        )
        .unwrap();
    let replica = Arc::new(Db::open_replica(&rdir, opts(), pin).unwrap());
    let (stop, task) = spawn_replica(replica.clone(), leader.sock.clone());
    wait_converged(&leader.db, &replica).await;
    assert_same_state(&leader.db, &replica);
    assert_eq!(wal_bytes(leader.db.dir()), wal_bytes(&rdir));
    let _ = stop.send(());
    task.await.unwrap().unwrap();

    // The replica directory refuses to open as a writable store, or under another pin.
    drop(replica);
    assert!(matches!(
        Db::open(&rdir, opts()),
        Err(WdbxError::ReadOnly(_))
    ));
    assert!(matches!(
        Db::open_replica(&rdir, opts(), [7u8; 32]),
        Err(WdbxError::KeyError(_))
    ));
    leader.stop().await;
}

#[test]
fn retry_after_partial_wal_recovery_appends_only_the_missing_frames() {
    let dir = tempfile::tempdir().unwrap();
    let leader = Db::open(dir.path().join("leader"), opts()).unwrap();
    for i in 0..5 {
        leader
            .put_block(BlockDraft::simple("notes", format!("row {i}"), i))
            .unwrap();
    }
    let id = ReplicationIdentity::load_or_create(leader.dir()).unwrap();
    let frames = leader.wal_frames(1, 5, usize::MAX).unwrap();
    let (seq, hash) = leader.wal_head();
    let batch = id.attest(&frames, seq, hash);
    let rdir = dir.path().join("replica");
    let open = || Db::open_replica(&rdir, opts(), id.public_key()).unwrap();
    {
        let replica = open();
        let registry = id.sign_registry(leader.key_records()).unwrap();
        replica.install_leader_registry(&registry).unwrap();
        assert_eq!(replica.apply_replicated(&frames, &batch).unwrap(), 5);
    }

    // Recreate a terminal segment with two complete frames and half of the third.
    let segments = wdbx::wal::list_segments(&rdir.join("wal")).unwrap();
    assert_eq!(segments.len(), 1);
    let tail = frames[2].len() / 2;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&segments[0].1)
        .unwrap()
        .set_len((frames[0].len() + frames[1].len() + tail) as u64)
        .unwrap();
    let replica = open();
    assert_eq!(replica.open_report().truncated_tail_bytes, tail as u64);
    assert_eq!(replica.wal_head().0, 2);
    assert_eq!(replica.apply_replicated(&frames, &batch).unwrap(), 5);
    assert_same_state(&leader, &replica);
    let expected_wal = wal_bytes(leader.dir());
    assert_eq!(wal_bytes(&rdir), expected_wal);

    // A lost acknowledgement and a delayed older batch both report the current head.
    assert_eq!(replica.apply_replicated(&frames, &batch).unwrap(), 5);
    let older = id.attest(&frames[1..3], 3, leader.wal_hash_at(3).unwrap());
    assert_eq!(replica.apply_replicated(&frames[1..3], &older).unwrap(), 5);
    assert_eq!(wal_bytes(&rdir), expected_wal);
    drop(replica);
    assert_same_state(&leader, &open());
}

#[tokio::test]
async fn tampered_reordered_or_foreign_batches_are_rejected_at_their_seq() {
    let dir = tempfile::tempdir().unwrap();
    let leader = Db::open(dir.path().join("leader"), opts()).unwrap();
    for i in 0..5 {
        leader
            .put_block(BlockDraft::simple("c", format!("m{i}"), i))
            .unwrap();
    }
    let id = ReplicationIdentity::load_or_create(leader.dir()).unwrap();
    let replica = Db::open_replica(dir.path().join("replica"), opts(), id.public_key()).unwrap();
    let attest = |frames: &[Vec<u8>], signer: &ReplicationIdentity| -> Attestation {
        let last = wdbx::wal::decode_frame(frames.last().unwrap()).unwrap();
        signer.attest(frames, last.seq, last.hash)
    };
    let frames = leader.wal_frames(1, 5, usize::MAX).unwrap();

    // A flipped payload byte under the genuine attestation.
    let genuine = attest(&frames, &id);
    let mut flipped = frames.clone();
    let n = flipped[2].len();
    flipped[2][n - 1] ^= 1;
    assert!(matches!(
        replica.apply_replicated(&flipped, &genuine),
        Err(WdbxError::ReplicationRejected { .. })
    ));

    // Re-attested by someone other than the pinned leader.
    let forger = ReplicationIdentity::load_or_create(&dir.path().join("forger")).unwrap();
    assert!(matches!(
        replica.apply_replicated(&flipped, &attest(&flipped, &forger)),
        Err(WdbxError::ReplicationRejected { .. })
    ));

    // Intact frames (CRC and chain valid) attested by a forger: only the pin stops this.
    assert!(matches!(
        replica.apply_replicated(&frames, &attest(&frames, &forger)),
        Err(WdbxError::ReplicationRejected { .. })
    ));

    // A timestamp rewritten with a recomputed CRC: the hash chain does not cover ts_ms, so only
    // the attestation over the exact bytes exposes it.
    let mut retimed = frames.clone();
    let mut rec = wdbx::wal::decode_frame(&retimed[1]).unwrap();
    rec.ts_ms += 1;
    retimed[1] = wdbx::wal::encode_frame(&rec).unwrap();
    assert!(matches!(
        replica.apply_replicated(&retimed, &genuine),
        Err(WdbxError::ReplicationRejected { .. })
    ));

    // Genuinely attested but skipping seq 1: rejected at the first frame, seq 2.
    let skipping = frames[1..3].to_vec();
    match replica.apply_replicated(&skipping, &attest(&skipping, &id)) {
        Err(WdbxError::ReplicationRejected { seq, .. }) => assert_eq!(seq, 2),
        other => panic!("expected rejection at seq 2, got {other:?}"),
    }
    assert_eq!(
        replica.stats().head_seq,
        0,
        "nothing applied from rejected batches"
    );

    // The genuine batch applies.
    assert_eq!(replica.apply_replicated(&frames, &genuine).unwrap(), 5);
    assert_eq!(replica.stats().wal_head_hash, leader.stats().wal_head_hash);

    // Even a signed retry with the same chained head must reproduce the stored timestamps.
    let recorded = wal_bytes(replica.dir());
    assert!(matches!(
        replica.apply_replicated(&retimed, &attest(&retimed, &id)),
        Err(WdbxError::ReplicationRejected { seq: 2, .. })
    ));
    assert_eq!(wal_bytes(replica.dir()), recorded);
}

#[tokio::test]
async fn wrong_pin_divergence_and_ahead_replicas_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let leader = start_leader(dir.path()).await;
    for i in 0..4 {
        leader
            .db
            .put_block(BlockDraft::simple("c", format!("m{i}"), i))
            .unwrap();
    }
    let client = WdbxClient::connect_uds(&leader.sock).await.unwrap();

    let wrong = Arc::new(Db::open_replica(dir.path().join("wrong"), opts(), [9u8; 32]).unwrap());
    let err = wdbx_client::run_replica(wrong, &client, std::future::pending())
        .await
        .unwrap_err();
    assert!(matches!(err, WdbxError::KeyError(_)), "{err}");

    let err = client.stream_wal(3, [1u8; 32]).await.unwrap_err();
    assert!(err.to_string().contains("diverged at seq 2"), "{err}");
    let err = client.stream_wal(50, [0u8; 32]).await.unwrap_err();
    assert!(err.to_string().contains("ahead of the leader"), "{err}");
    leader.stop().await;
}

#[tokio::test]
async fn a_replayed_old_registry_cannot_undo_a_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let leader = Db::open(dir.path().join("leader"), opts()).unwrap();
    let id = ReplicationIdentity::load_or_create(leader.dir()).unwrap();
    let replica = Db::open_replica(dir.path().join("replica"), opts(), id.public_key()).unwrap();
    let old_key = leader.stats().active_key_id;
    let stale = id.sign_registry(leader.key_records()).unwrap();
    replica.install_leader_registry(&stale).unwrap();

    leader.rotate_key(10, None).unwrap();
    leader
        .revoke_key(&old_key, 20, true, "compromised".into())
        .unwrap();
    let fresh = id.sign_registry(leader.key_records()).unwrap();
    replica.install_leader_registry(&fresh).unwrap();
    replica.install_leader_registry(&stale).unwrap();

    let rec = replica
        .key_records()
        .into_iter()
        .find(|k| k.key_id == old_key)
        .unwrap();
    assert!(rec.compromised, "stale registry must not clear compromise");
    assert_eq!(rec.status, wdbx::KeyStatus::Revoked);
}
