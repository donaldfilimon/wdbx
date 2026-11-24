pub mod anomaly;
pub mod approx;
pub mod auth;
pub mod blobs;
pub mod cbor;
pub mod checkpoint;
pub mod crypto;
pub mod dek;
pub mod error;
pub mod fsutil;
pub mod hnsw;
pub mod index;
pub mod mvcc;
pub mod ops;
pub mod pattern;
pub mod poison_bench;
pub mod replica;
pub mod retrieval;
pub mod schema;
pub mod search;
pub mod shard;
pub mod store;
pub mod wal;
pub mod write_gate;

pub use anomaly::AnomalyReport;
pub use approx::SearchMode;
pub use cbor::{CANONICAL_PROFILE_ID, commitment_digest, from_canonical_bytes, to_canonical_bytes};
pub use crypto::{KeyCheckOutcome, KeyRecord, KeyRegistry, KeyStatus, NodeSigner};
pub use error::{Result, WdbxError};
pub use index::{IndexHit, Metric, VectorIndex};
pub use mvcc::{
    Db, DbOptions, DbStats, RecoveryReport, VerifyIssue, VerifyReport, current_unix_ms,
};
pub use pattern::{
    AuthorityLevel, ComplexityClass, DEFAULT_PATTERN_TABLE_CAPACITY, PATTERN_ID_VERSION,
    PatternBenchReport, PatternEntry, PatternExclusion, PatternInsert, PatternMatch, PatternQuery,
    PatternQueryResult, PatternSample, PatternScope, PatternTable, PatternTableConfig,
    PatternTableMeta, ScopeDenialReason, SensitivityLevel, compute_exact_digest,
    compute_pattern_auth_id, run_pattern_benchmark,
};
pub use poison_bench::{PoisonBenchReport, run_poison_benchmark};
pub use retrieval::{
    EvidenceBreakdown, ExclusionKind, ExclusionReason, RetrievalQuery, RetrievalResult,
    RetrievalWeights, ScoredHit,
};
pub use schema::{
    ActionRecord, BlobRef, BlockDraft, BlockId, OutcomeRecord, ProvEdge, ProvEdgeKind, Provenance,
    ResourceSnapshot, RetentionClass, SCHEMA_VERSION, StateSummary, WDBXBlock, WalKind, WalPayload,
    WalRecord,
};
pub use shard::{Shard, Snapshot};
pub use store::{EmbeddedStore, WdbxStore};
pub use wal::FsyncPolicy;
pub use write_gate::{WriteGateConfig, WriteGateDecision, WriteGateSignals};
