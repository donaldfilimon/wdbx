//! Parallel sharded exact vector search across MVCC snapshots.

use crate::error::Result;
use crate::index::{IndexHit, Metric};
use crate::shard::Snapshot;
use rayon::prelude::*;

pub fn parallel_search(
    snap: &Snapshot,
    collection: &str,
    embedder_id: &str,
    query: &[f32],
    metric: Metric,
    k: usize,
) -> Result<Vec<IndexHit>> {
    if k == 0 {
        return Ok(Vec::new());
    }
    let shard_results: Vec<Result<Vec<IndexHit>>> = if snap.shards.len() <= 1 {
        snap.shards
            .iter()
            .map(|s| s.search(collection, embedder_id, query, metric, k))
            .collect()
    } else {
        snap.shards
            .par_iter()
            .map(|s| s.search(collection, embedder_id, query, metric, k))
            .collect()
    };

    let mut merged = Vec::new();
    for res in shard_results {
        merged.extend(res?);
    }

    match metric {
        Metric::Cosine => merged.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.block_id.cmp(&b.block_id))
        }),
        Metric::L2 => merged.sort_by(|a, b| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| a.block_id.cmp(&b.block_id))
        }),
    }
    merged.truncate(k);
    Ok(merged)
}
