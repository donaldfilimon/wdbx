//! Operational telemetry shared by `wdbxd` and its clients (transport-level, never durable).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Upper bounds (microseconds) of the latency histogram buckets; the last bucket is open-ended.
pub const LATENCY_BUCKETS_US: [u64; 8] =
    [100, 500, 1_000, 5_000, 10_000, 50_000, 250_000, 1_000_000];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodMetrics {
    pub requests: u64,
    /// Responses carrying a non-OK gRPC status (including authentication failures).
    pub errors: u64,
    /// Counts per `LATENCY_BUCKETS_US` bucket, plus one overflow bucket.
    pub latency_buckets: Vec<u64>,
    pub total_latency_us: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub uptime_ms: u64,
    pub head_seq: u64,
    pub wal_bytes: u64,
    /// Unix-socket connections refused because the peer uid was not allowed.
    pub rejected_peers: u64,
    /// Requests refused for a missing or invalid token.
    pub auth_failures: u64,
    /// Keyed by gRPC method path, e.g. `/wdbx.MemoryService/PutBlock`.
    pub methods: BTreeMap<String, MethodMetrics>,
}
