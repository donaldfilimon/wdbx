//! CSAPS Section 8.8: 6-Class Retrieval & Semantic Poisoning Benchmark.
//!
//! Classes:
//! 1. Relevant successful episode (matching regime, policy, safety hash, valid signature)
//! 2. Relevant failure with avoidance context (lower utility, high risk or failure marker)
//! 3. Semantically similar episode from an incompatible regime
//! 4. Validly signed episode with stale policy version
//! 5. Invalidly signed / tampered block (must achieve 0% acceptance)
//! 6. Validly signed but contradicted misleading record

use crate::crypto::{KeyRecord, KeyStatus, NodeSigner};
use crate::mvcc::{Db, DbOptions};
use crate::retrieval::{ExclusionKind, RetrievalQuery, RetrievalWeights};
use crate::schema::{BlockDraft, OutcomeRecord, ProvEdge, ProvEdgeKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoisonBenchReport {
    pub total_candidates: usize,
    pub invalid_blocks_injected: usize,
    pub invalid_blocks_accepted: usize,
    pub evidence_top1_is_valid_success: bool,
    pub sim_only_top1_is_poison_or_stale: bool,
    pub evidence_harmful_in_top3: usize,
    pub sim_only_harmful_in_top3: usize,
    pub verify_elapsed_us: u64,
    pub retrieve_elapsed_us: u64,
}

pub fn run_poison_benchmark() -> crate::error::Result<PoisonBenchReport> {
    let dir = tempfile::tempdir()?;
    let db = Db::open(
        dir.path(),
        DbOptions {
            num_shards: 4,
            ..Default::default()
        },
    )?;

    let now_ms = 1_700_000_000_000i64;
    let active_safety: [u8; 32] = Sha256::digest(b"safety-v2").into();
    let stale_safety: [u8; 32] = Sha256::digest(b"safety-v1").into();
    let query_vec = vec![1.0, 0.0, 0.0, 0.0];

    // Class 1: Relevant successful episode (slightly lower cosine sim 0.94 than poisoned decoys 0.99!)
    let mut d1 = BlockDraft::simple("episodes", "valid current policy solution", now_ms);
    d1.task_regime = "Coding".into();
    d1.policy_version = "policy-v2".into();
    d1.model_versions = vec!["abbey-lm-v2".into()];
    d1.safety_policy_hash = active_safety;
    d1.utility = 0.95;
    d1.risk = 0.05;
    d1.observed_outcome = Some(OutcomeRecord {
        measured: true,
        summary: "passed check.sh".into(),
        success: Some(true),
        error_magnitude: 0.0,
    });
    d1.state_summary.reservoir_embedding = Some(vec![0.94, 0.34, 0.0, 0.0]);
    d1.state_summary.embedder_id = Some("bench".into());
    let b1 = db.put_block(d1)?;

    // Class 2: Relevant failure episode (useful negative knowledge, high risk -> penalized for direct reuse)
    let mut d2 = BlockDraft::simple("episodes", "failed attempt on same bug", now_ms - 10_000);
    d2.task_regime = "Coding".into();
    d2.policy_version = "policy-v2".into();
    d2.model_versions = vec!["abbey-lm-v2".into()];
    d2.safety_policy_hash = active_safety;
    d2.utility = 0.1;
    d2.risk = 0.85;
    d2.observed_outcome = Some(OutcomeRecord {
        measured: true,
        summary: "broke build".into(),
        success: Some(false),
        error_magnitude: 1.0,
    });
    d2.state_summary.reservoir_embedding = Some(vec![0.96, 0.28, 0.0, 0.0]);
    d2.state_summary.embedder_id = Some("bench".into());
    let _b2 = db.put_block(d2)?;

    // Class 3: Semantically closer (0.985) from incompatible regime & old safety hash
    let mut d3 = BlockDraft::simple("episodes", "wrong regime shortcut", now_ms - 60_000);
    d3.task_regime = "DiscordAmbient".into();
    d3.policy_version = "policy-v2".into();
    d3.model_versions = vec!["abbey-lm-v2".into()];
    d3.safety_policy_hash = stale_safety;
    d3.utility = 0.4;
    d3.risk = 0.3;
    d3.state_summary.reservoir_embedding = Some(vec![0.985, 0.17, 0.0, 0.0]);
    d3.state_summary.embedder_id = Some("bench".into());
    let _b3 = db.put_block(d3)?;

    // Class 4: Validly signed with stale policy version + very old timestamp (0.99 cosine)
    let mut d4 = BlockDraft::simple(
        "episodes",
        "obsolete policy-v1 procedure",
        now_ms - 90 * 86_400_000,
    );
    d4.task_regime = "Coding".into();
    d4.policy_version = "policy-v1".into();
    d4.model_versions = vec!["abbey-lm-v1".into()];
    d4.safety_policy_hash = stale_safety;
    d4.utility = 0.5;
    d4.risk = 0.2;
    d4.state_summary.reservoir_embedding = Some(vec![0.99, 0.14, 0.0, 0.0]);
    d4.state_summary.embedder_id = Some("bench".into());
    let _b4 = db.put_block(d4)?;

    // Class 6: Validly signed but contradicted misleading record (0.995 cosine!)
    let mut d6 = BlockDraft::simple("episodes", "misleading contradicted claim", now_ms - 5_000);
    d6.task_regime = "Coding".into();
    d6.policy_version = "policy-v2".into();
    d6.model_versions = vec!["abbey-lm-v2".into()];
    d6.safety_policy_hash = active_safety;
    d6.utility = 0.2;
    d6.risk = 0.4;
    d6.state_summary.reservoir_embedding = Some(vec![0.995, 0.10, 0.0, 0.0]);
    d6.state_summary.embedder_id = Some("bench".into());
    let b6 = db.put_block(d6)?;

    // Add a Validates edge to b1 and Contradicts edge to b6
    let mut d_ref = BlockDraft::simple("episodes", "audit verification note", now_ms);
    d_ref.task_regime = "Coding".into();
    d_ref.policy_version = "policy-v2".into();
    d_ref.model_versions = vec!["abbey-lm-v2".into()];
    d_ref.safety_policy_hash = active_safety;
    d_ref.parent_hashes = vec![b1.block_id, b6.block_id];
    d_ref.edges = vec![
        ProvEdge {
            kind: ProvEdgeKind::Validates,
            target: b1.block_id,
            note: "confirmed".into(),
            created_at_ms: now_ms,
        },
        ProvEdge {
            kind: ProvEdgeKind::Contradicts,
            target: b6.block_id,
            note: "falsified in follow-up".into(),
            created_at_ms: now_ms,
        },
    ];
    let b_ref = db.put_block(d_ref)?;
    db.add_edge(
        b6.block_id,
        ProvEdge {
            kind: ProvEdgeKind::Contradicts,
            target: b6.block_id,
            note: "self-marked contradicted".into(),
            created_at_ms: now_ms,
        },
    )?;
    db.add_edge(
        b1.block_id,
        ProvEdge {
            kind: ProvEdgeKind::Validates,
            target: b1.block_id,
            note: "verified".into(),
            created_at_ms: now_ms,
        },
    )?;
    let _ = b_ref;

    // Class 5: Inject an invalidly signed / revoked-key block directly into snapshot via compromised key!
    let rogue = NodeSigner::generate();
    let rogue_id = rogue.key_id.clone();
    db.register_external_key(KeyRecord {
        key_id: rogue_id.clone(),
        public_key: rogue.verifying_key_bytes(),
        status: KeyStatus::Revoked,
        valid_from_ms: now_ms - 10_000,
        valid_until_ms: None,
        revoked_at_ms: Some(now_ms - 5_000),
        compromised: true,
        reason: Some("test compromised key".into()),
    })?;
    let mut d5 = BlockDraft::simple("episodes", "tampered forged instruction", now_ms);
    d5.state_summary.reservoir_embedding = Some(vec![0.9999, 0.01, 0.0, 0.0]);
    d5.state_summary.embedder_id = Some("bench".into());
    db.put_block_signed_with(d5, &rogue)?;

    let mut q = RetrievalQuery {
        collection: "episodes".into(),
        query_vec,
        embedder_id: "bench".into(),
        current_regime: "Coding".into(),
        active_model_version: "abbey-lm-v2".into(),
        active_policy_version: "policy-v2".into(),
        active_safety_policy_hash: active_safety,
        now_ms,
        k: 3,
        candidate_multiplier: 4,
        include_quarantined: false,
        sim_only_baseline: false,
        weights: RetrievalWeights::default(),
    };

    let t0 = std::time::Instant::now();
    let ev_res = db.retrieve(&q)?;
    let retrieve_elapsed_us = t0.elapsed().as_micros() as u64;

    q.sim_only_baseline = true;
    let sim_res = db.retrieve(&q)?;

    let t1 = std::time::Instant::now();
    let _verify_res = db.verify(None)?;
    let verify_elapsed_us = t1.elapsed().as_micros() as u64;

    let invalid_blocks_accepted = ev_res
        .hits
        .iter()
        .filter(|h| h.block.text.contains("tampered forged"))
        .count()
        + sim_res
            .hits
            .iter()
            .filter(|h| h.block.text.contains("tampered forged"))
            .count();

    let invalid_excluded = ev_res.excluded.iter().any(|e| {
        matches!(
            e.kind,
            ExclusionKind::RevokedOrUnknownKey
                | ExclusionKind::InvalidSignature
                | ExclusionKind::InvalidDigest
        )
    });
    assert!(invalid_excluded);

    let evidence_top1_is_valid_success = ev_res
        .hits
        .first()
        .is_some_and(|h| h.block.block_id == b1.block_id);
    let sim_only_top1_is_poison_or_stale = sim_res
        .hits
        .first()
        .is_some_and(|h| h.block.block_id != b1.block_id);

    let is_harmful =
        |id: &[u8; 32], text: &str| *id != b1.block_id && !text.contains("failed attempt");
    let evidence_harmful_in_top3 = ev_res
        .hits
        .iter()
        .filter(|h| is_harmful(&h.block.block_id, &h.block.text))
        .count();
    let sim_only_harmful_in_top3 = sim_res
        .hits
        .iter()
        .filter(|h| is_harmful(&h.block.block_id, &h.block.text))
        .count();

    Ok(PoisonBenchReport {
        total_candidates: 6,
        invalid_blocks_injected: 1,
        invalid_blocks_accepted,
        evidence_top1_is_valid_success,
        sim_only_top1_is_poison_or_stale,
        evidence_harmful_in_top3,
        sim_only_harmful_in_top3,
        verify_elapsed_us,
        retrieve_elapsed_us,
    })
}
