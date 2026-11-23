//! Logical CSAPS/WDBX block schema, W3C PROV-DM lineage edges, and WAL records.

use crate::cbor::{CANONICAL_PROFILE_ID, commitment_digest};
use crate::error::{Result, WdbxError};
use crate::pattern::{PatternEntry, PatternTableMeta};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub type BlockId = [u8; 32];

pub const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ResourceSnapshot {
    pub energy_j: f32,
    pub latency_ms: f32,
    pub compute_units: f32,
    pub memory_bytes: u64,
    pub network_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StateSummary {
    pub reservoir_embedding: Option<Vec<f32>>,
    pub embedder_id: Option<String>,
    pub habituation_summary: Vec<f32>,
    pub regime_posterior: Vec<(String, f32)>,
    pub resource_state: ResourceSnapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRef {
    pub sha256: [u8; 32],
    pub media_type: String,
    pub byte_len: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionRecord {
    pub tool: String,
    pub args_json: String,
    pub status: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutcomeRecord {
    pub measured: bool,
    pub summary: String,
    pub success: Option<bool>,
    pub error_magnitude: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RetentionClass {
    Standard,
    Ephemeral,
    Hold,
    Encrypted,
    Redacted,
    Tombstone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProvEdgeKind {
    Used,
    Generated,
    DerivedFrom,
    AssociatedWith,
    Validates,
    Contradicts,
    Supersedes,
    Quarantines,
    Revokes,
    Redacts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvEdge {
    pub kind: ProvEdgeKind,
    pub target: BlockId,
    pub note: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub model_versions: Vec<String>,
    pub policy_version: String,
    pub calibration_versions: Vec<String>,
    pub safety_policy_hash: [u8; 32],
    pub canonicalization_profile: String,
    pub parent_hashes: Vec<BlockId>,
    pub edges: Vec<ProvEdge>,
    pub payload_hash: [u8; 32],
    pub signer_key_id: String,
    pub signature: Vec<u8>,
}

/// Header + payload portion hashed by `cbor-profile-v1` (excluding `payload_hash`, `signer_key_id`, `signature`).
#[derive(Debug, Clone, Serialize)]
struct BlockCommitmentHeader<'a> {
    schema_version: u32,
    seq: u64,
    collection: &'a str,
    created_at_utc_ms: i64,
    monotonic_time_range: (u64, u64),
    source_node: &'a str,
    actor_or_agent: &'a str,
    task_id: &'a str,
    task_regime: &'a str,
    model_versions: &'a [String],
    policy_version: &'a str,
    calibration_versions: &'a [String],
    safety_policy_hash: &'a [u8; 32],
    canonicalization_profile: &'a str,
}

#[derive(Debug, Clone, Serialize)]
struct BlockCommitmentPayload<'a> {
    state_summary: &'a StateSummary,
    observation_refs: &'a [BlobRef],
    retrieved_parent_blocks: &'a [BlockId],
    action_sequence: &'a [ActionRecord],
    predicted_outcome: &'a Option<OutcomeRecord>,
    observed_outcome: &'a Option<OutcomeRecord>,
    utility: f32,
    uncertainty: f32,
    risk: f32,
    novelty: f32,
    text: &'a str,
    meta_cbor: serde_json::Value,
    retention: RetentionClass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WDBXBlock {
    pub block_id: BlockId,
    pub seq: u64,
    pub schema_version: u32,
    pub collection: String,
    pub created_at_utc_ms: i64,
    pub monotonic_time_range: (u64, u64),
    pub source_node: String,
    pub actor_or_agent: String,
    pub task_id: String,
    pub task_regime: String,
    pub state_summary: StateSummary,
    pub observation_refs: Vec<BlobRef>,
    pub retrieved_parent_blocks: Vec<BlockId>,
    pub action_sequence: Vec<ActionRecord>,
    pub predicted_outcome: Option<OutcomeRecord>,
    pub observed_outcome: Option<OutcomeRecord>,
    pub utility: f32,
    pub uncertainty: f32,
    pub risk: f32,
    pub novelty: f32,
    pub text: String,
    pub meta: serde_json::Value,
    pub retention: RetentionClass,
    pub provenance: Provenance,
}

impl WDBXBlock {
    pub fn compute_commitment(&self) -> Result<(Vec<u8>, [u8; 32])> {
        let header = BlockCommitmentHeader {
            schema_version: self.schema_version,
            seq: self.seq,
            collection: &self.collection,
            created_at_utc_ms: self.created_at_utc_ms,
            monotonic_time_range: self.monotonic_time_range,
            source_node: &self.source_node,
            actor_or_agent: &self.actor_or_agent,
            task_id: &self.task_id,
            task_regime: &self.task_regime,
            model_versions: &self.provenance.model_versions,
            policy_version: &self.provenance.policy_version,
            calibration_versions: &self.provenance.calibration_versions,
            safety_policy_hash: &self.provenance.safety_policy_hash,
            canonicalization_profile: &self.provenance.canonicalization_profile,
        };
        let payload = BlockCommitmentPayload {
            state_summary: &self.state_summary,
            observation_refs: &self.observation_refs,
            retrieved_parent_blocks: &self.retrieved_parent_blocks,
            action_sequence: &self.action_sequence,
            predicted_outcome: &self.predicted_outcome,
            observed_outcome: &self.observed_outcome,
            utility: self.utility,
            uncertainty: self.uncertainty,
            risk: self.risk,
            novelty: self.novelty,
            text: &self.text,
            meta_cbor: self.meta.clone(),
            retention: self.retention,
        };
        commitment_digest(&header, &payload, &self.provenance.parent_hashes)
    }

    pub fn verify_digest(&self) -> Result<()> {
        if self.provenance.canonicalization_profile != CANONICAL_PROFILE_ID {
            return Err(WdbxError::DigestMismatch {
                seq: self.seq,
                detail: format!(
                    "unsupported profile {}",
                    self.provenance.canonicalization_profile
                ),
            });
        }
        let (_, digest) = self.compute_commitment()?;
        if digest != self.provenance.payload_hash || digest != self.block_id {
            return Err(WdbxError::DigestMismatch {
                seq: self.seq,
                detail: "computed commitment digest differs from block_id/payload_hash".into(),
            });
        }
        Ok(())
    }

    pub fn signature_array(&self) -> Result<[u8; 64]> {
        self.provenance
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| WdbxError::InvalidSignature {
                seq: self.seq,
                detail: format!(
                    "expected 64-byte signature, found {}",
                    self.provenance.signature.len()
                ),
            })
    }
}

/// Caller-supplied draft converted into a signed `WDBXBlock` by `Db`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockDraft {
    pub collection: String,
    pub created_at_utc_ms: i64,
    pub monotonic_time_range: (u64, u64),
    pub source_node: String,
    pub actor_or_agent: String,
    pub task_id: String,
    pub task_regime: String,
    pub state_summary: StateSummary,
    pub observation_refs: Vec<BlobRef>,
    pub retrieved_parent_blocks: Vec<BlockId>,
    pub action_sequence: Vec<ActionRecord>,
    pub predicted_outcome: Option<OutcomeRecord>,
    pub observed_outcome: Option<OutcomeRecord>,
    pub utility: f32,
    pub uncertainty: f32,
    pub risk: f32,
    pub novelty: f32,
    pub text: String,
    pub meta: serde_json::Value,
    pub retention: RetentionClass,
    pub model_versions: Vec<String>,
    pub policy_version: String,
    pub calibration_versions: Vec<String>,
    pub safety_policy_hash: [u8; 32],
    pub parent_hashes: Vec<BlockId>,
    pub edges: Vec<ProvEdge>,
}

impl BlockDraft {
    pub fn simple(collection: impl Into<String>, text: impl Into<String>, now_ms: i64) -> Self {
        Self {
            collection: collection.into(),
            created_at_utc_ms: now_ms,
            monotonic_time_range: (0, 0),
            source_node: "local".into(),
            actor_or_agent: "abbey".into(),
            task_id: String::new(),
            task_regime: "Chat".into(),
            state_summary: StateSummary::default(),
            observation_refs: Vec::new(),
            retrieved_parent_blocks: Vec::new(),
            action_sequence: Vec::new(),
            predicted_outcome: None,
            observed_outcome: None,
            utility: 0.5,
            uncertainty: 0.2,
            risk: 0.0,
            novelty: 0.5,
            text: text.into(),
            meta: serde_json::Value::Null,
            retention: RetentionClass::Standard,
            model_versions: vec!["abbey-lm-0.1".into()],
            policy_version: "policy-v1".into(),
            calibration_versions: vec!["cal-v1".into()],
            safety_policy_hash: Sha256::digest(b"default-safety").into(),
            parent_hashes: Vec::new(),
            edges: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum WalKind {
    PutBlock = 1,
    DeleteBlock = 2,
    RevertGlobal = 3,
    RevertCollection = 4,
    EdgeUpdate = 5,
    KeyEvent = 6,
    Tombstone = 7,
    Meta = 8,
    CreatePatternTable = 9,
    InsertPattern = 10,
}

impl WalKind {
    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            1 => Ok(Self::PutBlock),
            2 => Ok(Self::DeleteBlock),
            3 => Ok(Self::RevertGlobal),
            4 => Ok(Self::RevertCollection),
            5 => Ok(Self::EdgeUpdate),
            6 => Ok(Self::KeyEvent),
            7 => Ok(Self::Tombstone),
            8 => Ok(Self::Meta),
            9 => Ok(Self::CreatePatternTable),
            10 => Ok(Self::InsertPattern),
            _ => Err(WdbxError::WalCorrupt {
                offset: 0,
                detail: format!("unknown WAL record kind {v}"),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WalPayload {
    PutBlock(Box<WDBXBlock>),
    DeleteBlock {
        block_id: BlockId,
        reason: String,
        ts_ms: i64,
    },
    RevertGlobal {
        target_seq: u64,
        reason: String,
        ts_ms: i64,
        signer_key_id: String,
        signature: Vec<u8>,
    },
    RevertCollection {
        collection: String,
        target_seq: u64,
        reason: String,
        ts_ms: i64,
        signer_key_id: String,
        signature: Vec<u8>,
    },
    EdgeUpdate {
        source_block: BlockId,
        edge: ProvEdge,
    },
    KeyEvent {
        record: crate::crypto::KeyRecord,
    },
    Tombstone {
        block_id: BlockId,
        reason: String,
        ts_ms: i64,
    },
    Meta {
        key: String,
        value: String,
    },
    CreatePatternTable(PatternTableMeta),
    InsertPattern {
        table_name: String,
        entry: PatternEntry,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalRecord {
    pub seq: u64,
    pub ts_ms: i64,
    pub kind: WalKind,
    pub prev_hash: [u8; 32],
    pub hash: [u8; 32],
    pub payload_bytes: Vec<u8>,
}

impl WalRecord {
    pub fn compute_hash(
        prev_hash: &[u8; 32],
        seq: u64,
        kind: WalKind,
        payload_bytes: &[u8],
    ) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(prev_hash);
        hasher.update(seq.to_le_bytes());
        hasher.update([kind as u8]);
        hasher.update(payload_bytes);
        hasher.finalize().into()
    }
}
