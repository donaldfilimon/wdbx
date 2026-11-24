//! CSAPS Section 4.8 & 6.5: 8-Term Evidence-Weighted Retrieval with Cryptographic Verification (R7, R8).

use crate::crypto::{KeyCheckOutcome, KeyRegistry, KeyStatus};
use crate::error::{Result, WdbxError};
use crate::index::IndexHit;
use crate::index::Metric;
use crate::schema::{BlockId, ProvEdgeKind, RetentionClass, WDBXBlock};
use crate::search::parallel_search;
use crate::shard::Snapshot;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

const MAX_BACKTRACE_HOPS: u32 = 8;
const MAX_BACKTRACE_NODES: usize = 64;

fn default_authority_weight() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalWeights {
    pub lambda_sim: f32,
    pub lambda_regime: f32,
    pub lambda_utility: f32,
    pub lambda_provenance: f32,
    pub lambda_reuse_risk: f32,
    pub lambda_staleness: f32,
    pub lambda_version_delta: f32,
    pub lambda_constraint_delta: f32,
    pub staleness_half_life_ms: f64,
}

impl Default for RetrievalWeights {
    fn default() -> Self {
        Self {
            lambda_sim: 1.0,
            lambda_regime: 0.45,
            lambda_utility: 0.35,
            lambda_provenance: 0.50,
            lambda_reuse_risk: 0.80,
            lambda_staleness: 0.30,
            lambda_version_delta: 0.65,
            lambda_constraint_delta: 0.70,
            staleness_half_life_ms: 30.0 * 24.0 * 3600.0 * 1000.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalQuery {
    pub collection: String,
    pub query_vec: Vec<f32>,
    pub embedder_id: String,
    pub current_regime: String,
    pub active_model_version: String,
    pub active_policy_version: String,
    pub active_safety_policy_hash: [u8; 32],
    pub now_ms: i64,
    pub k: usize,
    pub candidate_multiplier: usize,
    pub include_quarantined: bool,
    pub sim_only_baseline: bool,
    pub weights: RetrievalWeights,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceBreakdown {
    pub total_score: f32,
    pub sim_raw: f32,
    pub sim_term: f32,
    pub regime_compat_term: f32,
    pub utility_term: f32,
    pub provenance_term: f32,
    pub reuse_risk_penalty: f32,
    pub staleness_penalty: f32,
    pub version_delta_penalty: f32,
    pub constraint_delta_penalty: f32,
    pub provenance_confidence: f32,
    pub cryptographic_valid: bool,
    pub contradicted: bool,
    pub quarantined: bool,
    pub superseded: bool,
    #[serde(default)]
    pub revoked: bool,
    /// R8 invariant: cryptographic validity establishes origin/integrity only, never semantic truth.
    pub integrity_is_not_truth: bool,
    #[serde(default = "default_authority_weight")]
    pub authority_weight: f32,
    #[serde(default)]
    pub backtrace_hops: u32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoredHit {
    pub block: WDBXBlock,
    pub breakdown: EvidenceBreakdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExclusionKind {
    InvalidDigest,
    InvalidSignature,
    RevokedOrUnknownKey,
    Quarantined,
    Superseded,
    Revoked,
    Tombstoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExclusionReason {
    pub block_id: BlockId,
    pub seq: u64,
    pub kind: ExclusionKind,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalResult {
    pub hits: Vec<ScoredHit>,
    pub excluded: Vec<ExclusionReason>,
    pub index_root_hash: [u8; 32],
}

pub fn verify_block_cryptographically(
    block: &WDBXBlock,
    keys: &KeyRegistry,
) -> std::result::Result<(), ExclusionKind> {
    if block.verify_digest().is_err() {
        return Err(ExclusionKind::InvalidDigest);
    }
    let sig = match block.signature_array() {
        Ok(s) => s,
        Err(_) => return Err(ExclusionKind::InvalidSignature),
    };
    match keys.check_key_at(&block.provenance.signer_key_id, block.created_at_utc_ms) {
        KeyCheckOutcome::Valid => {}
        _ => return Err(ExclusionKind::RevokedOrUnknownKey),
    }
    if keys
        .verify_block_signature(
            &block.provenance.signer_key_id,
            block.created_at_utc_ms,
            &block.provenance.payload_hash,
            &sig,
        )
        .is_err()
    {
        return Err(ExclusionKind::InvalidSignature);
    }
    Ok(())
}

/// Evaluates `RetrievalQuery` against an MVCC `Snapshot` and `KeyRegistry`.
pub fn retrieve(
    snap: &Snapshot,
    keys: &KeyRegistry,
    query: &RetrievalQuery,
) -> Result<RetrievalResult> {
    retrieve_with_candidates(snap, keys, query, |cand_k| {
        parallel_search(
            snap,
            &query.collection,
            &query.embedder_id,
            &query.query_vec,
            Metric::Cosine,
            cand_k,
        )
    })
}

/// Like [`retrieve`], with the semantic candidate set produced by `candidates(cand_k)` (for
/// example an approximate index). Scoring, exclusion and evidence are unchanged.
pub fn retrieve_with_candidates(
    snap: &Snapshot,
    keys: &KeyRegistry,
    query: &RetrievalQuery,
    candidates: impl FnOnce(usize) -> Result<Vec<IndexHit>>,
) -> Result<RetrievalResult> {
    if !query.query_vec.iter().all(|x| x.is_finite()) {
        return Err(WdbxError::InvalidArgument(
            "query_vec must contain only finite values".into(),
        ));
    }
    let w = &query.weights;
    if !w.lambda_sim.is_finite()
        || !w.lambda_regime.is_finite()
        || !w.lambda_utility.is_finite()
        || !w.lambda_provenance.is_finite()
        || !w.lambda_reuse_risk.is_finite()
        || !w.lambda_staleness.is_finite()
        || !w.lambda_version_delta.is_finite()
        || !w.lambda_constraint_delta.is_finite()
        || !w.staleness_half_life_ms.is_finite()
    {
        return Err(WdbxError::InvalidArgument(
            "retrieval weights must be finite".into(),
        ));
    }
    if query.k == 0 {
        return Ok(RetrievalResult {
            hits: Vec::new(),
            excluded: Vec::new(),
            index_root_hash: snap.index_root_hash(),
        });
    }
    if query.query_vec.is_empty() {
        return Err(WdbxError::InvalidArgument(
            "query_vec must be non-empty".into(),
        ));
    }

    let mult = query.candidate_multiplier.max(4);
    let cand_k = query.k.saturating_mul(mult).max(32);
    let raw_hits = candidates(cand_k)?;

    // Gather incoming graph annotations (Contradicts, Quarantines, Supersedes, Revokes, Validates)
    // across all edge-bearing blocks in the snapshot (including cross-collection governance/audit
    // blocks), ignoring tombstoned or cryptographically unverified blocks.
    let mut contradicted_ids: HashSet<BlockId> = HashSet::new();
    let mut quarantined_ids: HashSet<BlockId> = HashSet::new();
    let mut superseded_ids: HashSet<BlockId> = HashSet::new();
    let mut revoked_ids: HashSet<BlockId> = HashSet::new();
    let mut validation_counts: HashMap<BlockId, i32> = HashMap::new();

    for blk in snap.iter_edge_sources() {
        if blk.retention == RetentionClass::Tombstone {
            continue;
        }
        if verify_block_cryptographically(blk, keys).is_err() {
            continue;
        }
        for edge in &blk.provenance.edges {
            match edge.kind {
                ProvEdgeKind::Contradicts => {
                    contradicted_ids.insert(edge.target);
                }
                ProvEdgeKind::Quarantines => {
                    quarantined_ids.insert(edge.target);
                }
                ProvEdgeKind::Supersedes => {
                    superseded_ids.insert(edge.target);
                }
                ProvEdgeKind::Revokes => {
                    revoked_ids.insert(edge.target);
                }
                ProvEdgeKind::Validates => {
                    *validation_counts.entry(edge.target).or_insert(0) += 1;
                }
                _ => {}
            }
        }
    }

    let mut excluded = Vec::new();
    let mut scored = Vec::new();

    for hit in raw_hits {
        let Some(blk) = snap.get(&hit.block_id) else {
            continue;
        };

        if blk.retention == RetentionClass::Tombstone {
            excluded.push(ExclusionReason {
                block_id: blk.block_id,
                seq: blk.seq,
                kind: ExclusionKind::Tombstoned,
                detail: "cryptographically erased tombstone".into(),
            });
            continue;
        }

        // Cryptographic verification runs first even in baseline mode (R8 / Table 7 WDBX tamper test).
        if let Err(kind) = verify_block_cryptographically(blk, keys) {
            excluded.push(ExclusionReason {
                block_id: blk.block_id,
                seq: blk.seq,
                kind,
                detail: "failed cryptographic digest, key status, or Ed25519 signature check"
                    .into(),
            });
            continue;
        }

        let is_quarantined = quarantined_ids.contains(&blk.block_id);
        let is_superseded = superseded_ids.contains(&blk.block_id);
        let is_contradicted = contradicted_ids.contains(&blk.block_id);
        let is_revoked = revoked_ids.contains(&blk.block_id);

        if !query.sim_only_baseline && is_quarantined && !query.include_quarantined {
            excluded.push(ExclusionReason {
                block_id: blk.block_id,
                seq: blk.seq,
                kind: ExclusionKind::Quarantined,
                detail: "block quarantined by provenance edge".into(),
            });
            continue;
        }

        if !query.sim_only_baseline && is_superseded {
            excluded.push(ExclusionReason {
                block_id: blk.block_id,
                seq: blk.seq,
                kind: ExclusionKind::Superseded,
                detail: "block superseded by newer record".into(),
            });
            continue;
        }

        if !query.sim_only_baseline && is_revoked {
            excluded.push(ExclusionReason {
                block_id: blk.block_id,
                seq: blk.seq,
                kind: ExclusionKind::Revoked,
                detail: "block revoked by provenance edge".into(),
            });
            continue;
        }

        let breakdown = if query.sim_only_baseline {
            EvidenceBreakdown {
                total_score: hit.score,
                sim_raw: hit.score,
                sim_term: hit.score,
                regime_compat_term: 0.0,
                utility_term: 0.0,
                provenance_term: 0.0,
                reuse_risk_penalty: 0.0,
                staleness_penalty: 0.0,
                version_delta_penalty: 0.0,
                constraint_delta_penalty: 0.0,
                provenance_confidence: 1.0,
                cryptographic_valid: true,
                contradicted: is_contradicted,
                quarantined: is_quarantined,
                superseded: is_superseded,
                revoked: is_revoked,
                integrity_is_not_truth: true,
                authority_weight: 1.0,
                backtrace_hops: 0,
                reasons: vec!["similarity-only baseline".into()],
            }
        } else {
            let ctx = CausalBacktraceContext {
                snap,
                keys,
                contradicted_ids: &contradicted_ids,
                quarantined_ids: &quarantined_ids,
                superseded_ids: &superseded_ids,
                revoked_ids: &revoked_ids,
                validation_counts: &validation_counts,
            };
            score_block(
                blk,
                hit.score,
                query,
                is_contradicted,
                is_quarantined,
                is_superseded,
                is_revoked,
                *validation_counts.get(&blk.block_id).unwrap_or(&0),
                &ctx,
            )
        };

        scored.push(ScoredHit {
            block: blk.clone(),
            breakdown,
        });
    }

    scored.sort_by(|a, b| b.breakdown.total_score.total_cmp(&a.breakdown.total_score));
    scored.truncate(query.k);

    Ok(RetrievalResult {
        hits: scored,
        excluded,
        index_root_hash: snap.index_root_hash(),
    })
}

struct CausalBacktraceContext<'a> {
    snap: &'a Snapshot,
    keys: &'a KeyRegistry,
    contradicted_ids: &'a HashSet<BlockId>,
    quarantined_ids: &'a HashSet<BlockId>,
    superseded_ids: &'a HashSet<BlockId>,
    revoked_ids: &'a HashSet<BlockId>,
    validation_counts: &'a HashMap<BlockId, i32>,
}

fn is_untrusted_actor(actor: &str, source: &str) -> bool {
    let a = actor.trim().to_ascii_lowercase();
    let s = source.trim().to_ascii_lowercase();
    matches!(
        a.as_str(),
        "" | "external" | "untrusted" | "guest" | "unknown"
    ) || matches!(
        s.as_str(),
        "" | "external" | "untrusted" | "guest" | "unknown"
    )
}

fn backtrace_causal_authority(
    blk: &WDBXBlock,
    revoked_direct: bool,
    ctx: &CausalBacktraceContext<'_>,
) -> (f32, u32, Vec<String>) {
    let mut authority: f32 = 1.0;
    let mut reasons = Vec::new();
    let mut push_reason = |msg: String| {
        if !reasons.contains(&msg) {
            reasons.push(msg);
        }
    };

    if let Some(krec) = ctx.keys.get(&blk.provenance.signer_key_id)
        && krec.status == KeyStatus::Rotated
    {
        authority -= 0.05;
    }
    if is_untrusted_actor(&blk.actor_or_agent, &blk.source_node) {
        authority -= 0.20;
        push_reason("untrusted or unknown actor/source authority".into());
    }
    if revoked_direct
        || blk
            .provenance
            .edges
            .iter()
            .any(|e| e.kind == ProvEdgeKind::Revokes && e.target == blk.block_id)
    {
        authority -= 0.65;
        push_reason("revoked by provenance edge".into());
    }

    let mut visited: HashSet<BlockId> = HashSet::new();
    visited.insert(blk.block_id);
    let mut queue: VecDeque<(BlockId, u32)> = VecDeque::new();
    for &pid in blk
        .provenance
        .parent_hashes
        .iter()
        .chain(blk.retrieved_parent_blocks.iter())
    {
        if visited.insert(pid) {
            queue.push_back((pid, 1));
        }
    }

    let mut visited_nodes = 0usize;
    let mut max_hops = 0u32;

    while let Some((anc_id, hop)) = queue.pop_front() {
        if visited_nodes >= MAX_BACKTRACE_NODES {
            break;
        }
        visited_nodes += 1;
        max_hops = max_hops.max(hop);
        let decay = 0.5_f32.powi((hop - 1) as i32);

        let Some(anc) = ctx.snap.get(&anc_id) else {
            authority -= 0.08 * decay;
            push_reason(format!("missing ancestor at hop {hop}"));
            continue;
        };

        let crypto_ok = match verify_block_cryptographically(anc, ctx.keys) {
            Ok(()) => true,
            Err(kind) => {
                authority -= 0.60 * decay;
                push_reason(format!(
                    "ancestor failed cryptographic check ({kind:?}) at hop {hop}"
                ));
                false
            }
        };

        let tombstoned = anc.retention == RetentionClass::Tombstone;
        if tombstoned {
            authority -= 0.30 * decay;
            push_reason(format!("ancestor tombstoned at hop {hop}"));
        }

        let mut anc_contradicted = ctx.contradicted_ids.contains(&anc.block_id);
        let mut anc_quarantined = ctx.quarantined_ids.contains(&anc.block_id);
        let mut anc_revoked = ctx.revoked_ids.contains(&anc.block_id);
        let mut anc_superseded = ctx.superseded_ids.contains(&anc.block_id);
        let mut anc_validations = *ctx.validation_counts.get(&anc.block_id).unwrap_or(&0);

        if crypto_ok && !tombstoned {
            for edge in &anc.provenance.edges {
                if edge.target == anc.block_id {
                    match edge.kind {
                        ProvEdgeKind::Contradicts => anc_contradicted = true,
                        ProvEdgeKind::Quarantines => anc_quarantined = true,
                        ProvEdgeKind::Revokes => anc_revoked = true,
                        ProvEdgeKind::Supersedes => anc_superseded = true,
                        ProvEdgeKind::Validates => anc_validations += 1,
                        _ => {}
                    }
                }
            }
        }

        if anc_contradicted {
            authority -= 0.45 * decay;
            push_reason(format!("ancestor contradicted at hop {hop}"));
        }
        if anc_quarantined {
            authority -= 0.55 * decay;
            push_reason(format!("ancestor quarantined at hop {hop}"));
        }
        if anc_revoked {
            authority -= 0.55 * decay;
            push_reason(format!("ancestor revoked at hop {hop}"));
        }
        if anc_superseded {
            authority -= 0.15 * decay;
            push_reason(format!("ancestor superseded at hop {hop}"));
        }
        if anc.observed_outcome.as_ref().and_then(|o| o.success) == Some(false) {
            authority -= 0.20 * decay;
            push_reason(format!("ancestor had failed outcome at hop {hop}"));
        }

        if crypto_ok && !tombstoned && !anc_contradicted && !anc_quarantined && !anc_revoked {
            if anc_validations > 0 {
                authority += (anc_validations.min(3) as f32) * 0.04 * decay;
            }
            if anc.observed_outcome.as_ref().and_then(|o| o.success) == Some(true) {
                authority += 0.04 * decay;
            }
        }

        if ctx
            .keys
            .get(&anc.provenance.signer_key_id)
            .is_some_and(|r| r.status == KeyStatus::Rotated)
        {
            authority -= 0.03 * decay;
        }
        if is_untrusted_actor(&anc.actor_or_agent, &anc.source_node) {
            authority -= 0.10 * decay;
        }

        if hop < MAX_BACKTRACE_HOPS {
            for &next_id in anc
                .provenance
                .parent_hashes
                .iter()
                .chain(anc.retrieved_parent_blocks.iter())
            {
                if visited.insert(next_id) {
                    queue.push_back((next_id, hop + 1));
                }
            }
        }
    }

    let authority_weight = if authority.is_finite() {
        authority.clamp(0.05, 1.35)
    } else {
        0.05
    };
    (authority_weight, max_hops, reasons)
}

#[allow(clippy::too_many_arguments)]
fn score_block(
    blk: &WDBXBlock,
    sim_raw: f32,
    q: &RetrievalQuery,
    contradicted: bool,
    quarantined: bool,
    superseded: bool,
    revoked: bool,
    validations: i32,
    ctx: &CausalBacktraceContext<'_>,
) -> EvidenceBreakdown {
    let w = &q.weights;
    let (authority_weight, backtrace_hops, mut reasons) =
        backtrace_causal_authority(blk, revoked, ctx);

    // 1. Semantic similarity
    let sim_term = w.lambda_sim * sim_raw;

    // 2. Regime compatibility
    let regime_compat = if blk.task_regime == q.current_regime {
        1.0
    } else if blk.task_regime == "Any" || q.current_regime == "Any" {
        0.5
    } else {
        -0.5
    };
    let regime_compat_term = w.lambda_regime * regime_compat;
    if regime_compat < 0.0 {
        reasons.push(format!(
            "regime mismatch (block={}, current={})",
            blk.task_regime, q.current_regime
        ));
    }

    // 3. Outcome utility (plus failure avoidance hint)
    let outcome_adj = match &blk.observed_outcome {
        Some(o) if o.success == Some(true) => blk.utility,
        Some(o) if o.success == Some(false) => blk.utility - 0.5,
        _ => blk.utility,
    };
    let utility_term = w.lambda_utility * outcome_adj;

    // 4. Provenance confidence (parent completeness + validation edges - contradiction edges)
    let mut prov_conf = if blk.provenance.parent_hashes.is_empty() && blk.seq > 1 {
        0.70f32
    } else {
        0.85f32
    };
    prov_conf += (validations as f32) * 0.05;
    if contradicted {
        prov_conf -= 0.75;
        reasons.push("contradicted by later provenance edge".into());
    }
    if quarantined {
        prov_conf -= 0.50;
        reasons.push("quarantined".into());
    }
    let provenance_confidence = prov_conf.clamp(0.0, 1.0);
    let provenance_term =
        w.lambda_provenance * (provenance_confidence * authority_weight).clamp(0.0, 1.35);

    // 5. Reuse risk penalty
    let causal_deficit = (1.0 - authority_weight).max(0.0);
    let reuse_risk_raw = blk.risk
        + if contradicted { 0.6 } else { 0.0 }
        + if revoked { 0.7 } else { 0.0 }
        + 0.6 * causal_deficit;
    let reuse_risk_penalty = w.lambda_reuse_risk * reuse_risk_raw.clamp(0.0, 1.8);

    // 6. Staleness penalty
    let age_ms = (q.now_ms - blk.created_at_utc_ms).max(0) as f64;
    let half_life = w.staleness_half_life_ms.max(1.0);
    let staleness_raw = (1.0 - (-age_ms / half_life).exp()) as f32;
    let staleness_penalty = w.lambda_staleness * staleness_raw;

    // 7. Version delta penalty (model & policy versions)
    let mut ver_delta = 0.0f32;
    if !q.active_policy_version.is_empty()
        && blk.provenance.policy_version != q.active_policy_version
    {
        ver_delta += 0.6;
        reasons.push(format!(
            "stale policy version (block={}, active={})",
            blk.provenance.policy_version, q.active_policy_version
        ));
    }
    if !q.active_model_version.is_empty()
        && !blk
            .provenance
            .model_versions
            .iter()
            .any(|m| m == &q.active_model_version)
    {
        ver_delta += 0.4;
    }
    let version_delta_penalty = w.lambda_version_delta * ver_delta;

    // 8. Constraint / safety-policy delta penalty
    let constraint_delta = if blk.provenance.safety_policy_hash != q.active_safety_policy_hash {
        reasons.push("safety policy hash mismatch".into());
        1.0
    } else {
        0.0
    };
    let constraint_delta_penalty = w.lambda_constraint_delta * constraint_delta;

    let total_score = sim_term + regime_compat_term + utility_term + provenance_term
        - reuse_risk_penalty
        - staleness_penalty
        - version_delta_penalty
        - constraint_delta_penalty;

    if reasons.is_empty() {
        if backtrace_hops > 0 && authority_weight >= 1.0 {
            reasons.push("consistent regime, policy, and causal lineage".into());
        } else {
            reasons.push("consistent regime, policy, and provenance".into());
        }
    }

    EvidenceBreakdown {
        total_score,
        sim_raw,
        sim_term,
        regime_compat_term,
        utility_term,
        provenance_term,
        reuse_risk_penalty,
        staleness_penalty,
        version_delta_penalty,
        constraint_delta_penalty,
        provenance_confidence,
        cryptographic_valid: true,
        contradicted,
        quarantined,
        superseded,
        revoked,
        integrity_is_not_truth: true,
        authority_weight,
        backtrace_hops,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
    use crate::crypto::NodeSigner;
    use crate::mvcc::{Db, DbOptions};
    use crate::schema::{BlockDraft, OutcomeRecord, ProvEdge, ProvEdgeKind};
    use crate::wal::FsyncPolicy;
    use sha2::{Digest, Sha256};

    fn test_query(now_ms: i64, sim_only: bool) -> RetrievalQuery {
        RetrievalQuery {
            collection: "mem".into(),
            query_vec: vec![1.0, 0.0, 0.0, 0.0],
            embedder_id: "e".into(),
            current_regime: "Chat".into(),
            active_model_version: "abbey-lm-0.1".into(),
            active_policy_version: "policy-v1".into(),
            active_safety_policy_hash: Sha256::digest(b"default-safety").into(),
            now_ms,
            k: 5,
            candidate_multiplier: 4,
            include_quarantined: false,
            sim_only_baseline: sim_only,
            weights: RetrievalWeights::default(),
        }
    }

    #[test]
    fn causal_backtrace_demotes_leaf_with_contradicted_or_quarantined_ancestor() {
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

        let bad_root = db
            .put_block(BlockDraft::simple("mem", "bad root claim", 1000))
            .unwrap();
        let mut mid = BlockDraft::simple("mem", "derived via retrieved_parent_blocks", 1001);
        mid.retrieved_parent_blocks = vec![bad_root.block_id];
        let mid_blk = db.put_block(mid).unwrap();

        let mut poisoned_leaf = BlockDraft::simple("mem", "poisoned leaf", 1002);
        poisoned_leaf.parent_hashes = vec![mid_blk.block_id];
        poisoned_leaf.state_summary.reservoir_embedding = Some(vec![0.99, 0.14, 0.0, 0.0]);
        poisoned_leaf.state_summary.embedder_id = Some("e".into());
        let p_leaf = db.put_block(poisoned_leaf).unwrap();

        let clean_root = db
            .put_block(BlockDraft::simple("mem", "clean root", 1003))
            .unwrap();
        let mut clean_leaf = BlockDraft::simple("mem", "clean leaf", 1004);
        clean_leaf.parent_hashes = vec![clean_root.block_id];
        clean_leaf.state_summary.reservoir_embedding = Some(vec![0.94, 0.34, 0.0, 0.0]);
        clean_leaf.state_summary.embedder_id = Some("e".into());
        let c_leaf = db.put_block(clean_leaf).unwrap();

        // Quarantine bad_root and validate clean_root
        let mut judge = BlockDraft::simple("mem", "audit judgment", 1005);
        judge.edges = vec![
            ProvEdge {
                kind: ProvEdgeKind::Quarantines,
                target: bad_root.block_id,
                note: "tainted source".into(),
                created_at_ms: 1005,
            },
            ProvEdge {
                kind: ProvEdgeKind::Validates,
                target: clean_root.block_id,
                note: "verified".into(),
                created_at_ms: 1005,
            },
        ];
        db.put_block(judge).unwrap();

        let res = db.retrieve(&test_query(1006, false)).unwrap();
        assert_eq!(res.hits.len(), 2);
        assert_eq!(res.hits[0].block.block_id, c_leaf.block_id);
        assert_eq!(res.hits[1].block.block_id, p_leaf.block_id);
        assert!(res.hits[1].breakdown.authority_weight < 1.0);
        assert_eq!(res.hits[1].breakdown.backtrace_hops, 2);
        assert!(
            res.hits[1]
                .breakdown
                .reasons
                .iter()
                .any(|r| r.contains("ancestor quarantined at hop 2"))
        );
    }

    #[test]
    fn causal_backtrace_handles_cycles_diamonds_and_max_hops() {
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

        // Build a 10-hop chain (> MAX_BACKTRACE_HOPS = 8)
        let mut prev_id = None;
        for hop in 0..10usize {
            let mut d = BlockDraft::simple("mem", format!("chain-{hop}"), 2000 + hop as i64);
            if let Some(pid) = prev_id {
                d.parent_hashes = vec![pid];
                d.retrieved_parent_blocks = vec![pid]; // diamond/overlap
            }
            if hop == 9 {
                d.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
                d.state_summary.embedder_id = Some("e".into());
            }
            let b = db.put_block(d).unwrap();
            prev_id = Some(b.block_id);
        }
        let leaf_id = prev_id.unwrap();

        // Inject a synthetic cycle in Snapshot directly to verify cycle safety
        let snap = db.snapshot();
        let mut cyc_snap = (*snap).clone();
        let b0 = cyc_snap
            .list_collection("mem")
            .into_iter()
            .find(|b| b.text == "chain-0")
            .unwrap()
            .block_id;
        let mut root_clone = cyc_snap.get(&b0).unwrap().clone();
        root_clone.provenance.parent_hashes.push(leaf_id);
        cyc_snap.apply_put(root_clone).unwrap();

        let keys = KeyRegistry::in_memory_ephemeral();
        let leaf_blk = cyc_snap.get(&leaf_id).unwrap();
        let ctx = CausalBacktraceContext {
            snap: &cyc_snap,
            keys: &keys,
            contradicted_ids: &HashSet::new(),
            quarantined_ids: &HashSet::new(),
            superseded_ids: &HashSet::new(),
            revoked_ids: &HashSet::new(),
            validation_counts: &HashMap::new(),
        };
        let (aw, hops, _) = backtrace_causal_authority(leaf_blk, false, &ctx);
        assert!(aw.is_finite());
        assert_eq!(hops, MAX_BACKTRACE_HOPS);
    }

    #[test]
    fn causal_backtrace_penalizes_revoked_ancestor_key() {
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

        let rogue = NodeSigner::generate();
        let bad_parent = db
            .put_block_signed_with(BlockDraft::simple("mem", "rogue parent", 3000), &rogue)
            .unwrap();

        let mut leaf = BlockDraft::simple("mem", "active leaf over rogue parent", 3001);
        leaf.parent_hashes = vec![bad_parent.block_id];
        leaf.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        leaf.state_summary.embedder_id = Some("e".into());
        let leaf_blk = db.put_block(leaf).unwrap();

        let res = db.retrieve(&test_query(3002, false)).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].block.block_id, leaf_blk.block_id);
        assert!(res.hits[0].breakdown.authority_weight < 0.6);
        assert!(
            res.hits[0]
                .breakdown
                .reasons
                .iter()
                .any(|r| r.contains("ancestor failed cryptographic check"))
        );
    }

    #[test]
    fn causal_backtrace_rewards_validated_authoritative_lineage_and_keeps_finite_cbor() {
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

        let mut root = BlockDraft::simple("mem", "verified root", 4000);
        root.actor_or_agent = "abi".into();
        root.observed_outcome = Some(OutcomeRecord {
            measured: true,
            summary: "ok".into(),
            success: Some(true),
            error_magnitude: 0.0,
        });
        let root_blk = db.put_block(root).unwrap();
        db.add_edge(
            root_blk.block_id,
            ProvEdge {
                kind: ProvEdgeKind::Validates,
                target: root_blk.block_id,
                note: "verified".into(),
                created_at_ms: 4001,
            },
        )
        .unwrap();

        let mut leaf = BlockDraft::simple("mem", "validated leaf", 4002);
        leaf.parent_hashes = vec![root_blk.block_id];
        leaf.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        leaf.state_summary.embedder_id = Some("e".into());
        db.put_block(leaf).unwrap();

        let res = db.retrieve(&test_query(4003, false)).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert!(res.hits[0].breakdown.authority_weight > 1.0);
        assert_eq!(res.hits[0].breakdown.backtrace_hops, 1);
        assert!(res.hits[0].breakdown.authority_weight.is_finite());

        let cbor = to_canonical_bytes(&res).unwrap();
        let round: RetrievalResult = from_canonical_bytes(&cbor).unwrap();
        assert_eq!(
            round.hits[0].breakdown.backtrace_hops,
            res.hits[0].breakdown.backtrace_hops
        );
    }

    #[test]
    fn sim_only_baseline_leaves_backtrace_hops_zero_and_authority_one() {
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

        let root = db
            .put_block(BlockDraft::simple("mem", "root", 5000))
            .unwrap();
        let mut leaf = BlockDraft::simple("mem", "leaf", 5001);
        leaf.parent_hashes = vec![root.block_id];
        leaf.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        leaf.state_summary.embedder_id = Some("e".into());
        db.put_block(leaf).unwrap();

        let res = db.retrieve(&test_query(5002, true)).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].breakdown.backtrace_hops, 0);
        assert!((res.hits[0].breakdown.authority_weight - 1.0).abs() < 1e-6);
    }

    #[test]
    fn rogue_key_and_tombstone_edges_are_ignored() {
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

        let mut clean = BlockDraft::simple("mem", "clean target", 6000);
        clean.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        clean.state_summary.embedder_id = Some("e".into());
        let clean_blk = db.put_block(clean).unwrap();

        // Rogue unregistered signer attempts to quarantine clean_blk and validate a bad ancestor.
        let rogue = NodeSigner::generate();
        let mut rogue_block = BlockDraft::simple("mem", "rogue judge", 6001);
        rogue_block.edges = vec![
            ProvEdge {
                kind: ProvEdgeKind::Quarantines,
                target: clean_blk.block_id,
                note: "dos quarantine".into(),
                created_at_ms: 6001,
            },
            ProvEdge {
                kind: ProvEdgeKind::Revokes,
                target: clean_blk.block_id,
                note: "dos revoke".into(),
                created_at_ms: 6001,
            },
        ];
        db.put_block_signed_with(rogue_block, &rogue).unwrap();

        // Tombstoned block's edges must also be ignored.
        let mut tomb_judge = BlockDraft::simple("mem", "tombstone judge", 6002);
        tomb_judge.retention = RetentionClass::Tombstone;
        tomb_judge.edges = vec![ProvEdge {
            kind: ProvEdgeKind::Quarantines,
            target: clean_blk.block_id,
            note: "tombstone quarantine".into(),
            created_at_ms: 6002,
        }];
        db.put_block(tomb_judge).unwrap();

        let res = db.retrieve(&test_query(6003, false)).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].block.block_id, clean_blk.block_id);
        assert!(!res.hits[0].breakdown.quarantined);
        assert!(!res.hits[0].breakdown.revoked);
    }

    #[test]
    fn cross_collection_edges_affect_candidates_and_ancestors() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(
            dir.path(),
            DbOptions {
                num_shards: 4,
                fsync_policy: FsyncPolicy::Never,
                checkpoint_interval: 0,
                ..Default::default()
            },
        )
        .unwrap();

        let foreign_anc = db
            .put_block(BlockDraft::simple("other_col", "foreign ancestor", 7000))
            .unwrap();
        let mut leaf = BlockDraft::simple("mem", "leaf over foreign ancestor", 7001);
        leaf.parent_hashes = vec![foreign_anc.block_id];
        leaf.state_summary.reservoir_embedding = Some(vec![0.99, 0.14, 0.0, 0.0]);
        leaf.state_summary.embedder_id = Some("e".into());
        let leaf_blk = db.put_block(leaf).unwrap();

        let mut cand = BlockDraft::simple("mem", "candidate revoked cross-col", 7002);
        cand.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        cand.state_summary.embedder_id = Some("e".into());
        let cand_blk = db.put_block(cand).unwrap();

        // Governance block in "abi.audit" revokes cand_blk and quarantines foreign_anc.
        let mut audit = BlockDraft::simple("abi.audit", "cross-col audit", 7003);
        audit.edges = vec![
            ProvEdge {
                kind: ProvEdgeKind::Quarantines,
                target: foreign_anc.block_id,
                note: "quarantine foreign ancestor".into(),
                created_at_ms: 7003,
            },
            ProvEdge {
                kind: ProvEdgeKind::Revokes,
                target: cand_blk.block_id,
                note: "revoke candidate".into(),
                created_at_ms: 7003,
            },
        ];
        db.put_block(audit).unwrap();

        let res = db.retrieve(&test_query(7004, false)).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].block.block_id, leaf_blk.block_id);
        assert!(res.hits[0].breakdown.authority_weight < 1.0);
        assert!(
            res.hits[0]
                .breakdown
                .reasons
                .iter()
                .any(|r| r.contains("ancestor quarantined at hop 1"))
        );
        assert!(
            res.excluded
                .iter()
                .any(|e| e.block_id == cand_blk.block_id && e.kind == ExclusionKind::Revoked)
        );
    }

    #[test]
    fn direct_revokes_excludes_in_evidence_mode_and_flags_in_sim_only_baseline() {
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

        let mut rev = BlockDraft::simple("mem", "revoked block", 8000);
        rev.state_summary.reservoir_embedding = Some(vec![1.0, 0.0, 0.0, 0.0]);
        rev.state_summary.embedder_id = Some("e".into());
        let rev_blk = db.put_block(rev).unwrap();

        let mut ok = BlockDraft::simple("mem", "valid block", 8001);
        ok.state_summary.reservoir_embedding = Some(vec![0.9, 0.43, 0.0, 0.0]);
        ok.state_summary.embedder_id = Some("e".into());
        let ok_blk = db.put_block(ok).unwrap();

        let mut revoker = BlockDraft::simple("abi.audit", "revoke edge", 8002);
        revoker.edges = vec![ProvEdge {
            kind: ProvEdgeKind::Revokes,
            target: rev_blk.block_id,
            note: "revoked".into(),
            created_at_ms: 8002,
        }];
        db.put_block(revoker).unwrap();

        let ev_res = db.retrieve(&test_query(8003, false)).unwrap();
        assert_eq!(ev_res.hits.len(), 1);
        assert_eq!(ev_res.hits[0].block.block_id, ok_blk.block_id);
        assert!(!ev_res.hits[0].breakdown.revoked);
        assert!(
            ev_res
                .excluded
                .iter()
                .any(|e| e.block_id == rev_blk.block_id && e.kind == ExclusionKind::Revoked)
        );

        let sim_res = db.retrieve(&test_query(8003, true)).unwrap();
        let rev_hit = sim_res
            .hits
            .iter()
            .find(|h| h.block.block_id == rev_blk.block_id)
            .unwrap();
        assert!(rev_hit.breakdown.revoked);
    }

    #[test]
    fn non_finite_query_vec_and_weights_are_rejected() {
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

        let mut q_nan = test_query(9000, false);
        q_nan.query_vec = vec![f32::NAN, 0.0, 0.0, 0.0];
        assert!(matches!(
            db.retrieve(&q_nan),
            Err(WdbxError::InvalidArgument(_))
        ));

        let mut q_inf = test_query(9000, false);
        q_inf.query_vec = vec![f32::INFINITY, 0.0, 0.0, 0.0];
        assert!(matches!(
            db.retrieve(&q_inf),
            Err(WdbxError::InvalidArgument(_))
        ));

        let mut q_weight_nan = test_query(9000, false);
        q_weight_nan.weights.lambda_sim = f32::NAN;
        assert!(matches!(
            db.retrieve(&q_weight_nan),
            Err(WdbxError::InvalidArgument(_))
        ));
    }
}
