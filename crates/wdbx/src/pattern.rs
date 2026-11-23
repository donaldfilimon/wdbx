//! Pattern-Aware State Tables (Vocal Modulation §5, §11, §12).
//!
//! Provides complexity-classed Pattern Feature Authentication IDs (`v1:{class}:{hash}`),
//! unique table names, original-pattern storage with exact-duplicate rejection,
//! configurable capacity (default 20), 4-tuple `(purpose, retention, sensitivity, authority)`
//! scope gating, and `run_pattern_benchmark()`.

use crate::cbor::to_canonical_bytes;
use crate::error::{Result, WdbxError};
use crate::mvcc::{Db, DbOptions, current_unix_ms};
use crate::schema::{BlockId, RetentionClass};
use crate::wal::FsyncPolicy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use xxhash_rust::xxh3::xxh3_64;

pub const DEFAULT_PATTERN_TABLE_CAPACITY: usize = 20;
pub const PATTERN_ID_VERSION: &str = "v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ComplexityClass {
    Low,
    Medium,
    High,
}

impl ComplexityClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SensitivityLevel {
    Public = 0,
    Internal = 1,
    Confidential = 2,
    Restricted = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AuthorityLevel {
    Guest = 0,
    User = 1,
    Agent = 2,
    Operator = 3,
    Owner = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternScope {
    pub purpose: String,
    pub retention: RetentionClass,
    pub sensitivity: SensitivityLevel,
    pub authority: AuthorityLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternTableConfig {
    pub name: String,
    pub class: ComplexityClass,
    pub capacity: usize,
    pub scope: PatternScope,
}

impl PatternTableConfig {
    pub fn new(name: impl Into<String>, class: ComplexityClass, scope: PatternScope) -> Self {
        Self {
            name: name.into(),
            class,
            capacity: DEFAULT_PATTERN_TABLE_CAPACITY,
            scope,
        }
    }

    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    pub fn for_seed_pattern(
        class: ComplexityClass,
        seed: &PatternSample,
        capacity: Option<usize>,
        scope: PatternScope,
    ) -> Self {
        Self {
            name: compute_pattern_auth_id(class, seed),
            class,
            capacity: capacity.unwrap_or(DEFAULT_PATTERN_TABLE_CAPACITY),
            scope,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PatternSample {
    pub text: Option<String>,
    pub features: Vec<f32>,
    pub raw_bytes: Vec<u8>,
    pub tags: Vec<String>,
}

impl PatternSample {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    pub fn features(features: Vec<f32>) -> Self {
        Self {
            features,
            ..Default::default()
        }
    }

    pub fn composite(
        text: Option<String>,
        features: Vec<f32>,
        raw_bytes: Vec<u8>,
        tags: Vec<String>,
    ) -> Self {
        Self {
            text,
            features,
            raw_bytes,
            tags,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.features.iter().any(|f| !f.is_finite()) {
            return Err(WdbxError::InvalidArgument(
                "pattern sample features must be finite".into(),
            ));
        }
        Ok(())
    }
}

pub fn compute_exact_digest(sample: &PatternSample) -> Result<[u8; 32]> {
    sample.validate()?;
    let bytes = to_canonical_bytes(sample)?;
    Ok(Sha256::digest(&bytes).into())
}

/// Computes a versioned Pattern Feature Authentication ID `v1:{class}:{hash}`.
///
/// Similar patterns map to the same ID within a complexity class, with coarser grouping in `Low`
/// and finer discrimination in `Medium` and `High`.
pub fn compute_pattern_auth_id(class: ComplexityClass, sample: &PatternSample) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"wdbx-pattern-v1");
    hasher.update(class.as_str().as_bytes());

    if !sample.features.is_empty() {
        let mut norm_sq = 0.0f64;
        for &v in &sample.features {
            if v.is_finite() {
                let vf = v as f64;
                norm_sq += vf * vf;
            }
        }
        let norm = norm_sq.sqrt();
        let inv = if norm > 1e-12 { 1.0 / norm } else { 0.0 };

        let (bins, norm_buckets): (usize, f64) = match class {
            ComplexityClass::Low => (8, 2.0),
            ComplexityClass::Medium => (24, 8.0),
            ComplexityClass::High => (64, 32.0),
        };
        let norm_band = ((norm.min(16.0) / 16.0) * norm_buckets).round() as i32;
        hasher.update(b"feat");
        hasher.update(norm_band.to_le_bytes());

        let len = sample.features.len();
        for b in 0..bins {
            let start = (b * len) / bins;
            let end = (((b + 1) * len) / bins).max(start + 1).min(len);
            let mut sum = 0.0f64;
            let mut cnt = 0usize;
            for &v in &sample.features[start..end] {
                if v.is_finite() {
                    sum += (v as f64) * inv;
                    cnt += 1;
                }
            }
            let avg = if cnt > 0 { sum / (cnt as f64) } else { 0.0 };
            let q: i32 = match class {
                ComplexityClass::Low => {
                    if avg > 0.15 {
                        1
                    } else if avg < -0.15 {
                        -1
                    } else {
                        0
                    }
                }
                ComplexityClass::Medium => (avg * 4.0).round() as i32,
                ComplexityClass::High => (avg * 16.0).round() as i32,
            };
            hasher.update(q.to_le_bytes());
        }
    }

    if let Some(text) = &sample.text {
        let normalized: String = text
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        hasher.update(b"text");
        match class {
            ComplexityClass::Low => {
                let sig = text_simhash(&normalized, 16, false);
                hasher.update(sig.to_le_bytes());
            }
            ComplexityClass::Medium => {
                let sig = text_simhash(&normalized, 32, true);
                hasher.update(sig.to_le_bytes());
            }
            ComplexityClass::High => {
                let sig = xxh3_64(normalized.as_bytes());
                hasher.update(sig.to_le_bytes());
                hasher.update(Sha256::digest(normalized.as_bytes()));
            }
        }
    }

    if sample.text.is_none() && sample.features.is_empty() && !sample.raw_bytes.is_empty() {
        hasher.update(b"raw");
        match class {
            ComplexityClass::Low => {
                let sig = bytes_simhash(&sample.raw_bytes, 16);
                hasher.update(sig.to_le_bytes());
            }
            ComplexityClass::Medium => {
                let sig = bytes_simhash(&sample.raw_bytes, 32);
                hasher.update(sig.to_le_bytes());
            }
            ComplexityClass::High => {
                let sig = xxh3_64(&sample.raw_bytes);
                hasher.update(sig.to_le_bytes());
                hasher.update((sample.raw_bytes.len() as u64).to_le_bytes());
            }
        }
    }

    if !sample.tags.is_empty() && class != ComplexityClass::Low {
        let mut sorted_tags: Vec<&str> = sample.tags.iter().map(String::as_str).collect();
        sorted_tags.sort_unstable();
        hasher.update(b"tags");
        for t in sorted_tags {
            hasher.update(t.as_bytes());
            hasher.update([0u8]);
        }
    }

    let digest: [u8; 32] = hasher.finalize().into();
    let short_hex = hex::encode(&digest[..8]);
    format!("{PATTERN_ID_VERSION}:{}:{short_hex}", class.as_str())
}

fn text_simhash(normalized: &str, bits: usize, include_bigrams: bool) -> u64 {
    let mut acc = [0i64; 64];
    let words: Vec<&str> = normalized.split_whitespace().collect();
    for w in &words {
        accumulate_token(&mut acc, w.as_bytes(), bits, 2);
        let chars: Vec<char> = w.chars().collect();
        if chars.len() >= 3 {
            for win in chars.windows(3) {
                let mut buf = [0u8; 16];
                let mut n = 0usize;
                for &ch in win {
                    let s = ch.encode_utf8(&mut buf[n..]);
                    n += s.len();
                }
                accumulate_token(&mut acc, &buf[..n], bits, 1);
            }
        }
    }
    if include_bigrams && words.len() >= 2 {
        for pair in words.windows(2) {
            let bi = format!("{} {}", pair[0], pair[1]);
            accumulate_token(&mut acc, bi.as_bytes(), bits, 3);
        }
    }
    let mut out = 0u64;
    for (i, &val) in acc.iter().take(bits).enumerate() {
        if val >= 0 {
            out |= 1u64 << i;
        }
    }
    out
}

fn bytes_simhash(bytes: &[u8], bits: usize) -> u64 {
    let mut acc = [0i64; 64];
    if bytes.len() < 4 {
        accumulate_token(&mut acc, bytes, bits, 1);
    } else {
        for win in bytes.windows(4) {
            accumulate_token(&mut acc, win, bits, 1);
        }
    }
    let mut out = 0u64;
    for (i, &val) in acc.iter().take(bits).enumerate() {
        if val >= 0 {
            out |= 1u64 << i;
        }
    }
    out
}

fn accumulate_token(acc: &mut [i64; 64], token: &[u8], bits: usize, weight: i64) {
    let h = xxh3_64(token);
    for (i, slot) in acc.iter_mut().take(bits).enumerate() {
        if ((h >> i) & 1) == 1 {
            *slot += weight;
        } else {
            *slot -= weight;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternInsert {
    pub sample: PatternSample,
    pub source: String,
    pub created_at_ms: i64,
    pub linked_block_id: Option<BlockId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternEntry {
    pub entry_id: [u8; 32],
    pub pattern_id: String,
    pub exact_digest: [u8; 32],
    pub sample: PatternSample,
    pub created_at_ms: i64,
    pub seq: u64,
    pub source: String,
    pub linked_block_id: Option<BlockId>,
    pub signer_key_id: String,
    pub signature: Vec<u8>,
}

impl PatternEntry {
    pub fn commitment_digest(
        pattern_id: &str,
        exact_digest: &[u8; 32],
        seq: u64,
        created_at_ms: i64,
        source: &str,
        linked_block_id: &Option<BlockId>,
    ) -> Result<[u8; 32]> {
        let bytes = to_canonical_bytes(&(
            "pattern_entry_v1",
            pattern_id,
            exact_digest,
            seq,
            created_at_ms,
            source,
            linked_block_id,
        ))?;
        Ok(Sha256::digest(&bytes).into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternTableMeta {
    pub config: PatternTableConfig,
    pub created_at_ms: i64,
    pub seq: u64,
    pub signer_key_id: String,
    pub signature: Vec<u8>,
}

impl PatternTableMeta {
    pub fn commitment_digest(
        config: &PatternTableConfig,
        seq: u64,
        created_at_ms: i64,
    ) -> Result<[u8; 32]> {
        let bytes = to_canonical_bytes(&("pattern_table_v1", config, seq, created_at_ms))?;
        Ok(Sha256::digest(&bytes).into())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternTable {
    pub meta: PatternTableMeta,
    pub entries: Vec<PatternEntry>,
    pub exact_digests: BTreeSet<[u8; 32]>,
}

impl PatternTable {
    pub fn new(meta: PatternTableMeta) -> Self {
        Self {
            meta,
            entries: Vec::new(),
            exact_digests: BTreeSet::new(),
        }
    }

    pub fn insert_entry(&mut self, entry: PatternEntry) -> Result<()> {
        if self.exact_digests.contains(&entry.exact_digest) {
            return Err(WdbxError::DuplicatePattern(self.meta.config.name.clone()));
        }
        if self.entries.len() >= self.meta.config.capacity {
            return Err(WdbxError::TableCapacityExceeded {
                table: self.meta.config.name.clone(),
                capacity: self.meta.config.capacity,
            });
        }
        self.exact_digests.insert(entry.exact_digest);
        self.entries.push(entry);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternQuery {
    pub table_name: Option<String>,
    pub sample: Option<PatternSample>,
    pub pattern_id: Option<String>,
    pub purpose: String,
    pub allowed_retentions: Vec<RetentionClass>,
    pub max_sensitivity: SensitivityLevel,
    pub caller_authority: AuthorityLevel,
    pub strict_scope: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScopeDenialReason {
    PurposeMismatch,
    RetentionDisallowed,
    SensitivityExceeded,
    InsufficientAuthority,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternExclusion {
    pub table_name: String,
    pub reason: ScopeDenialReason,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternMatch {
    pub table_name: String,
    pub table_class: ComplexityClass,
    pub entry: PatternEntry,
    pub exact_match: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternQueryResult {
    pub matches: Vec<PatternMatch>,
    pub excluded: Vec<PatternExclusion>,
    pub index_root_hash: [u8; 32],
}

pub fn authorize_table(
    scope: &PatternScope,
    query: &PatternQuery,
) -> std::result::Result<(), (ScopeDenialReason, String)> {
    if matches!(
        scope.retention,
        RetentionClass::Tombstone | RetentionClass::Redacted
    ) {
        return Err((
            ScopeDenialReason::RetentionDisallowed,
            format!("retention {:?} is blocked", scope.retention),
        ));
    }
    let allowed = if query.allowed_retentions.is_empty() {
        &[RetentionClass::Standard][..]
    } else {
        query.allowed_retentions.as_slice()
    };
    if !allowed.contains(&scope.retention) {
        return Err((
            ScopeDenialReason::RetentionDisallowed,
            format!("retention {:?} not permitted by query", scope.retention),
        ));
    }
    if query.purpose != scope.purpose {
        return Err((
            ScopeDenialReason::PurposeMismatch,
            format!(
                "purpose mismatch: table='{}', query='{}'",
                scope.purpose, query.purpose
            ),
        ));
    }
    if scope.sensitivity > query.max_sensitivity {
        return Err((
            ScopeDenialReason::SensitivityExceeded,
            format!(
                "sensitivity {:?} exceeds max {:?}",
                scope.sensitivity, query.max_sensitivity
            ),
        ));
    }
    if query.caller_authority < scope.authority {
        return Err((
            ScopeDenialReason::InsufficientAuthority,
            format!(
                "caller authority {:?} below required {:?}",
                query.caller_authority, scope.authority
            ),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternBenchReport {
    pub total_samples_per_class: usize,
    pub unique_ids_low: usize,
    pub unique_ids_medium: usize,
    pub unique_ids_high: usize,
    pub collision_rate_low: f64,
    pub collision_rate_medium: f64,
    pub collision_rate_high: f64,
    pub duplicate_table_rejected: bool,
    pub duplicate_pattern_rejected: bool,
    pub originals_preserved: bool,
    pub default_capacity_20_enforced: bool,
    pub custom_capacity_enforced: bool,
    pub scope_enforcement_passed: bool,
    pub wal_and_rewind_verified: bool,
    pub all_checks_passed: bool,
}

pub fn run_pattern_benchmark() -> Result<PatternBenchReport> {
    // 1. Collision rates across Low / Medium / High on deterministic corpus of near-variants + distinct patterns
    let mut corpus = Vec::new();
    for group in 0..20usize {
        let base_vec: Vec<f32> = (0..32)
            .map(|d| (((group * 29 + d * 11) % 100) as f32 / 100.0) - 0.5)
            .collect();
        for variant in 0..3usize {
            let mut v = base_vec.clone();
            let (text, tags) = match variant {
                0 => (
                    format!("vocal modulate group {group} steady cadence"),
                    vec![format!("g{group}"), "base".into()],
                ),
                1 => {
                    // Minor normalization/jitter variant: Medium groups with variant 0; High distinguishes
                    v[0] += 0.03;
                    (
                        format!("vocal modulate group {group} steady  cadence"),
                        vec![format!("g{group}"), "base".into()],
                    )
                }
                _ => {
                    // Coarser semantic variant: Low still groups via SimHash; Medium & High distinguish
                    v[variant % 32] += 0.22;
                    (
                        format!("vocal modulate group {group} steady cadence pulse"),
                        vec![format!("g{group}"), "pulse".into()],
                    )
                }
            };
            corpus.push(PatternSample::composite(Some(text), v, Vec::new(), tags));
        }
    }
    let total = corpus.len();
    let count_unique = |class: ComplexityClass| -> usize {
        corpus
            .iter()
            .map(|s| compute_pattern_auth_id(class, s))
            .collect::<HashSet<_>>()
            .len()
    };
    let unique_ids_low = count_unique(ComplexityClass::Low);
    let unique_ids_medium = count_unique(ComplexityClass::Medium);
    let unique_ids_high = count_unique(ComplexityClass::High);
    let collision_rate = |u: usize| (total.saturating_sub(u)) as f64 / (total as f64);
    let collision_rate_low = collision_rate(unique_ids_low);
    let collision_rate_medium = collision_rate(unique_ids_medium);
    let collision_rate_high = collision_rate(unique_ids_high);

    // 2. End-to-end DB tests: unique names, original storage, duplicate rejection, capacity 20 & custom,
    // 4-axis scoping, WAL persistence, and global rewind.
    let tmp = tempfile::tempdir()?;
    let scope_std = PatternScope {
        purpose: "vocal_prosody".into(),
        retention: RetentionClass::Standard,
        sensitivity: SensitivityLevel::Internal,
        authority: AuthorityLevel::Agent,
    };

    let (
        duplicate_table_rejected,
        duplicate_pattern_rejected,
        originals_preserved,
        default_capacity_20_enforced,
        custom_capacity_enforced,
        scope_enforcement_passed,
        seq_after_create,
    ) = {
        let db = Db::open(
            tmp.path(),
            DbOptions {
                num_shards: 4,
                fsync_policy: FsyncPolicy::Never,
                checkpoint_interval: 10,
                ..Default::default()
            },
        )?;

        let cfg =
            PatternTableConfig::new("prosody-main", ComplexityClass::Medium, scope_std.clone());
        assert_eq!(cfg.capacity, DEFAULT_PATTERN_TABLE_CAPACITY);
        db.create_pattern_table(cfg.clone())?;
        let seq_after_create = db.stats().head_seq;

        let dup_table = matches!(
            db.create_pattern_table(cfg),
            Err(WdbxError::DuplicateTable(_))
        );

        // Fill up to default capacity 20 and verify duplicate rejection + original preservation + 21st overflow
        let sample0 = PatternSample::text("calm steady greeting");
        db.insert_pattern(
            "prosody-main",
            PatternInsert {
                sample: sample0.clone(),
                source: "bench".into(),
                created_at_ms: current_unix_ms(),
                linked_block_id: None,
            },
        )?;
        let dup_pat = matches!(
            db.insert_pattern(
                "prosody-main",
                PatternInsert {
                    sample: sample0.clone(),
                    source: "bench".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            ),
            Err(WdbxError::DuplicatePattern(_))
        );
        for i in 1..20usize {
            db.insert_pattern(
                "prosody-main",
                PatternInsert {
                    sample: PatternSample::text(format!("calm steady phrase {i}")),
                    source: "bench".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            )?;
        }
        let default_cap_ok = matches!(
            db.insert_pattern(
                "prosody-main",
                PatternInsert {
                    sample: PatternSample::text("overflow 21st pattern"),
                    source: "bench".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            ),
            Err(WdbxError::TableCapacityExceeded { capacity: 20, .. })
        );

        let custom_cfg = PatternTableConfig::new(
            "prosody-custom",
            ComplexityClass::Low,
            PatternScope {
                purpose: "tool_guard".into(),
                retention: RetentionClass::Hold,
                sensitivity: SensitivityLevel::Restricted,
                authority: AuthorityLevel::Operator,
            },
        )
        .with_capacity(2);
        db.create_pattern_table(custom_cfg)?;
        for i in 0..2 {
            db.insert_pattern(
                "prosody-custom",
                PatternInsert {
                    sample: PatternSample::text(format!("restricted pattern {i}")),
                    source: "bench".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            )?;
        }
        let custom_cap_ok = matches!(
            db.insert_pattern(
                "prosody-custom",
                PatternInsert {
                    sample: PatternSample::text("restricted overflow"),
                    source: "bench".into(),
                    created_at_ms: current_unix_ms(),
                    linked_block_id: None,
                },
            ),
            Err(WdbxError::TableCapacityExceeded { capacity: 2, .. })
        );

        let q_ok = db.query_patterns(&PatternQuery {
            table_name: Some("prosody-main".into()),
            sample: Some(sample0.clone()),
            pattern_id: None,
            purpose: "vocal_prosody".into(),
            allowed_retentions: vec![RetentionClass::Standard],
            max_sensitivity: SensitivityLevel::Internal,
            caller_authority: AuthorityLevel::Agent,
            strict_scope: true,
        })?;
        let orig_ok = q_ok
            .matches
            .iter()
            .any(|m| m.entry.sample == sample0 && m.exact_match);

        // Verify all 4 scope axes block unauthorized access
        let wrong_purpose = db.query_patterns(&PatternQuery {
            table_name: Some("prosody-main".into()),
            sample: None,
            pattern_id: None,
            purpose: "other_purpose".into(),
            allowed_retentions: vec![RetentionClass::Standard],
            max_sensitivity: SensitivityLevel::Internal,
            caller_authority: AuthorityLevel::Agent,
            strict_scope: false,
        })?;
        let wrong_ret = db.query_patterns(&PatternQuery {
            table_name: Some("prosody-custom".into()),
            sample: None,
            pattern_id: None,
            purpose: "tool_guard".into(),
            allowed_retentions: vec![RetentionClass::Standard],
            max_sensitivity: SensitivityLevel::Restricted,
            caller_authority: AuthorityLevel::Owner,
            strict_scope: false,
        })?;
        let wrong_sens = db.query_patterns(&PatternQuery {
            table_name: Some("prosody-custom".into()),
            sample: None,
            pattern_id: None,
            purpose: "tool_guard".into(),
            allowed_retentions: vec![RetentionClass::Hold],
            max_sensitivity: SensitivityLevel::Confidential,
            caller_authority: AuthorityLevel::Owner,
            strict_scope: false,
        })?;
        let wrong_auth = db.query_patterns(&PatternQuery {
            table_name: Some("prosody-custom".into()),
            sample: None,
            pattern_id: None,
            purpose: "tool_guard".into(),
            allowed_retentions: vec![RetentionClass::Hold],
            max_sensitivity: SensitivityLevel::Restricted,
            caller_authority: AuthorityLevel::Agent,
            strict_scope: false,
        })?;
        let strict_err = matches!(
            db.query_patterns(&PatternQuery {
                table_name: Some("prosody-custom".into()),
                sample: None,
                pattern_id: None,
                purpose: "tool_guard".into(),
                allowed_retentions: vec![RetentionClass::Hold],
                max_sensitivity: SensitivityLevel::Restricted,
                caller_authority: AuthorityLevel::Guest,
                strict_scope: true,
            }),
            Err(WdbxError::ScopeDenied(_))
        );

        let scope_ok = wrong_purpose.matches.is_empty()
            && wrong_purpose.excluded[0].reason == ScopeDenialReason::PurposeMismatch
            && wrong_ret.matches.is_empty()
            && wrong_ret.excluded[0].reason == ScopeDenialReason::RetentionDisallowed
            && wrong_sens.matches.is_empty()
            && wrong_sens.excluded[0].reason == ScopeDenialReason::SensitivityExceeded
            && wrong_auth.matches.is_empty()
            && wrong_auth.excluded[0].reason == ScopeDenialReason::InsufficientAuthority
            && strict_err;

        db.flush()?;
        (
            dup_table,
            dup_pat,
            orig_ok,
            default_cap_ok,
            custom_cap_ok,
            scope_ok,
            seq_after_create,
        )
    };

    // Reopen from checkpoint + WAL, verify, and rewind back to table creation
    let reopened = Db::open(
        tmp.path(),
        DbOptions {
            num_shards: 4,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 10,
            ..Default::default()
        },
    )?;
    let verify_ok = reopened.verify(None)?.ok;
    let tables_before_rewind = reopened.list_pattern_tables();
    let count_before = tables_before_rewind.len() == 2;
    reopened.rewind_to(seq_after_create, "pattern-bench rewind")?;
    let tables_after_rewind = reopened.list_pattern_tables();
    let wal_and_rewind_verified =
        verify_ok && count_before && tables_after_rewind.len() == 1 && reopened.verify(None)?.ok;

    let all_checks_passed = collision_rate_low >= collision_rate_medium
        && collision_rate_medium >= collision_rate_high
        && duplicate_table_rejected
        && duplicate_pattern_rejected
        && originals_preserved
        && default_capacity_20_enforced
        && custom_capacity_enforced
        && scope_enforcement_passed
        && wal_and_rewind_verified;

    Ok(PatternBenchReport {
        total_samples_per_class: total,
        unique_ids_low,
        unique_ids_medium,
        unique_ids_high,
        collision_rate_low,
        collision_rate_medium,
        collision_rate_high,
        duplicate_table_rejected,
        duplicate_pattern_rejected,
        originals_preserved,
        default_capacity_20_enforced,
        custom_capacity_enforced,
        scope_enforcement_passed,
        wal_and_rewind_verified,
        all_checks_passed,
    })
}
