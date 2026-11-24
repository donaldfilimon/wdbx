use std::sync::Arc;
use wdbx::{
    AuthorityLevel, BlockDraft, ComplexityClass, Db, DbOptions, PatternInsert, PatternQuery,
    PatternSample, PatternScope, PatternTableConfig, ProvEdge, ProvEdgeKind, RetentionClass,
    RetrievalQuery, RetrievalWeights, SensitivityLevel, WdbxError, WdbxStore, current_unix_ms,
};

#[tokio::test]
async fn wdbxd_uds_grpc_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Db::open(dir.path(), DbOptions::default()).unwrap());
    let sock = dir.path().join("wdbx.sock");
    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

    let srv_db = db.clone();
    let srv_sock = sock.clone();
    let srv = tokio::spawn(async move {
        wdbx_server::serve_uds(srv_db, srv_sock, async move {
            let _ = (&mut rx).await;
        })
        .await
        .unwrap();
    });

    for _ in 0..50 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let client = wdbx_client::WdbxClient::connect_uds(&sock).await.unwrap();
    let (ok, seq, _) = client.health().await.unwrap();
    assert!(ok);
    assert_eq!(seq, 0);

    let blk = client
        .put_block(BlockDraft::simple(
            "cli",
            "hello over uds",
            current_unix_ms(),
        ))
        .await
        .unwrap();
    let fetched = client.get_block(blk.block_id).await.unwrap().unwrap();
    assert_eq!(fetched.text, "hello over uds");

    let edge_seq = client
        .add_edge(
            blk.block_id,
            ProvEdge {
                kind: ProvEdgeKind::Validates,
                target: blk.block_id,
                note: "checked".into(),
                created_at_ms: current_unix_ms(),
            },
        )
        .await
        .unwrap();
    assert!(edge_seq >= 2);

    let vrep = client.verify(None).await.unwrap();
    assert!(vrep.ok);

    // Pattern-table gRPC round-trip & domain error preservation
    let scope = PatternScope {
        purpose: "uds_test".into(),
        retention: RetentionClass::Standard,
        sensitivity: SensitivityLevel::Internal,
        authority: AuthorityLevel::Agent,
    };
    let cfg = PatternTableConfig::new("uds-patterns", ComplexityClass::Medium, scope.clone())
        .with_capacity(2);
    let meta = client.create_pattern_table(cfg.clone()).await.unwrap();
    assert_eq!(meta.config.name, "uds-patterns");
    assert!(matches!(
        client.create_pattern_table(cfg).await,
        Err(WdbxError::DuplicateTable(_))
    ));

    let sample = PatternSample::text("uds vocal pattern");
    let _entry = client
        .insert_pattern(
            "uds-patterns".into(),
            PatternInsert {
                sample: sample.clone(),
                source: "uds".into(),
                created_at_ms: current_unix_ms(),
                linked_block_id: Some(blk.block_id),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        client
            .insert_pattern(
                "uds-patterns".into(),
                PatternInsert {
                    sample: sample.clone(),
                    source: "uds".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            )
            .await,
        Err(WdbxError::DuplicatePattern(_))
    ));
    client
        .insert_pattern(
            "uds-patterns".into(),
            PatternInsert {
                sample: PatternSample::text("second uds pattern"),
                source: "uds".into(),
                created_at_ms: current_unix_ms(),
                linked_block_id: None,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        client
            .insert_pattern(
                "uds-patterns".into(),
                PatternInsert {
                    sample: PatternSample::text("overflow pattern"),
                    source: "uds".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            )
            .await,
        Err(WdbxError::TableCapacityExceeded { capacity: 2, .. })
    ));

    let p_res = client
        .query_patterns(PatternQuery {
            table_name: Some("uds-patterns".into()),
            sample: Some(sample),
            pattern_id: None,
            purpose: "uds_test".into(),
            allowed_retentions: vec![RetentionClass::Standard],
            max_sensitivity: SensitivityLevel::Internal,
            caller_authority: AuthorityLevel::Agent,
            strict_scope: true,
        })
        .await
        .unwrap();
    assert_eq!(p_res.matches.len(), 1);
    assert!(p_res.matches[0].exact_match);
    assert!(matches!(
        client
            .query_patterns(PatternQuery {
                table_name: Some("uds-patterns".into()),
                sample: None,
                pattern_id: None,
                purpose: "uds_test".into(),
                allowed_retentions: vec![RetentionClass::Standard],
                max_sensitivity: SensitivityLevel::Internal,
                caller_authority: AuthorityLevel::Guest,
                strict_scope: true,
            })
            .await,
        Err(WdbxError::ScopeDenied(_))
    ));
    assert_eq!(client.list_pattern_tables().await.unwrap().len(), 1);

    // Causal backtrace fields round-trip in retrieve()
    let now = current_unix_ms();
    let mut child_draft = BlockDraft::simple("cli", "child over uds", now);
    child_draft.parent_hashes = vec![blk.block_id];
    child_draft.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
    child_draft.state_summary.embedder_id = Some("e".into());
    let child_blk = client.put_block(child_draft).await.unwrap();

    let ret = client
        .retrieve(RetrievalQuery {
            collection: "cli".into(),
            query_vec: vec![1.0, 0.0, 0.0, 0.0],
            embedder_id: "e".into(),
            current_regime: "Chat".into(),
            active_model_version: "abbey-lm-0.1".into(),
            active_policy_version: "policy-v1".into(),
            active_safety_policy_hash: child_blk.provenance.safety_policy_hash,
            now_ms: now + 1,
            k: 5,
            candidate_multiplier: 4,
            include_quarantined: false,
            sim_only_baseline: false,
            weights: RetrievalWeights::default(),
        })
        .await
        .unwrap();
    assert_eq!(ret.hits.len(), 1);
    assert_eq!(ret.hits[0].block.block_id, child_blk.block_id);
    assert_eq!(ret.hits[0].breakdown.backtrace_hops, 1);
    assert!(ret.hits[0].breakdown.authority_weight > 1.0);
    assert!(!ret.hits[0].breakdown.reasons.is_empty());

    let _ = tx.send(());
    srv.await.unwrap();
}

#[tokio::test]
async fn batch_put_and_blob_gc_over_uds() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Db::open(dir.path(), DbOptions::default()).unwrap());
    let sock = dir.path().join("wdbx.sock");
    let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
    let srv_db = db.clone();
    let srv_sock = sock.clone();
    let srv = tokio::spawn(async move {
        wdbx_server::serve_uds(srv_db, srv_sock, async move {
            let _ = (&mut rx).await;
        })
        .await
        .unwrap();
    });
    for _ in 0..50 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let client = wdbx_client::WdbxClient::connect_uds(&sock).await.unwrap();

    assert!(
        client
            .put_blocks_batch(Vec::new())
            .await
            .unwrap()
            .is_empty()
    );

    let drafts: Vec<BlockDraft> = (0..3000)
        .map(|i| {
            let mut d = BlockDraft::simple("batch3k", format!("b-{i}"), 1_000 + i);
            d.state_summary.reservoir_embedding = Some(vec![(i % 13) as f32 + 1.0, 1.0, 0.5, 0.25]);
            d.state_summary.embedder_id = Some("e4".into());
            d
        })
        .collect();
    let blocks = client.put_blocks_batch(drafts).await.unwrap();
    assert_eq!(blocks.len(), 3000);
    assert_eq!(blocks[2500].text, "b-2500");
    let stats = client.stats().await.unwrap();
    assert_eq!((stats.total_blocks, stats.total_vectors), (3000, 3000));

    let q = vec![6.0, 1.0, 0.5, 0.25];
    let exact = client
        .search_vectors(
            "batch3k".into(),
            "e4".into(),
            q.clone(),
            wdbx::Metric::Cosine,
            3,
        )
        .await
        .unwrap();
    let approx = client
        .search_vectors_with(
            "batch3k".into(),
            "e4".into(),
            q,
            wdbx::Metric::Cosine,
            3,
            wdbx::SearchMode::Approx { ef: 64 },
        )
        .await
        .unwrap();
    assert_eq!(approx.len(), 3);
    assert!(
        (approx[0].score - exact[0].score).abs() < 1e-5,
        "approx top-1 score matches exact"
    );

    let mut bad = BlockDraft::simple("batch3k", "wrong dim", 9_999);
    bad.state_summary.reservoir_embedding = Some(vec![0.1; 128]);
    bad.state_summary.embedder_id = Some("e4".into());
    match client.put_blocks_batch(vec![bad]).await {
        Err(e) => assert!(e.to_string().to_lowercase().contains("dimension"), "{e}"),
        Ok(_) => panic!("mismatched dimension accepted"),
    }
    assert_eq!(client.stats().await.unwrap().total_blocks, 3000);

    db.put_blob("text/plain", b"orphan upload").unwrap();
    assert_eq!(
        client
            .gc_blobs(std::time::Duration::from_secs(3600))
            .await
            .unwrap(),
        0
    );
    assert_eq!(client.gc_blobs(std::time::Duration::ZERO).await.unwrap(), 1);

    let _ = tx.send(());
    srv.await.unwrap();
}
