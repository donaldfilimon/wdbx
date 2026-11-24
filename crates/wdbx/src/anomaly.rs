//! L2 distance outlier / anomaly detection across shard vector slabs.

use crate::error::Result;
use crate::index::{Metric, l2_distance};
use crate::search::parallel_search;
use crate::shard::Snapshot;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnomalyReport {
    pub nearest_l2_distance: f32,
    pub baseline_mean_l2: f32,
    pub baseline_std_l2: f32,
    pub z_score: f32,
    pub sample_count: usize,
    pub is_outlier: bool,
}

/// Largest `sample_k` accepted. The baseline is an all-pairs 1-NN pass over the sample, so cost
/// grows with `sample_k` squared; 4096 vectors is about 16.8 million distance evaluations.
pub const MAX_ANOMALY_SAMPLE_K: usize = 4096;

/// Evaluates whether `query` is an L2 outlier relative to the intra-collection 1-NN distance
/// distribution in `(collection, embedder_id)`.
pub fn detect_l2_anomaly(
    snap: &Snapshot,
    collection: &str,
    embedder_id: &str,
    query: &[f32],
    sample_k: usize,
    k_sigma: f32,
) -> Result<AnomalyReport> {
    if sample_k > MAX_ANOMALY_SAMPLE_K {
        return Err(crate::error::WdbxError::InvalidArgument(format!(
            "sample_k {sample_k} exceeds the maximum of {MAX_ANOMALY_SAMPLE_K}"
        )));
    }
    let hits = parallel_search(snap, collection, embedder_id, query, Metric::L2, 1)?;
    let Some(best) = hits.first() else {
        return Ok(AnomalyReport {
            nearest_l2_distance: 0.0,
            baseline_mean_l2: 0.0,
            baseline_std_l2: 0.0,
            z_score: 0.0,
            sample_count: 0,
            is_outlier: false,
        });
    };
    let nearest = best.score;

    // Collect up to `sample_k` raw vectors from shards to estimate the collection's own 1-NN spread.
    let cap = sample_k.max(16);
    let mut sample_vecs: Vec<&[f32]> = Vec::new();
    for shard in &snap.shards {
        if let Some(slab) = shard.index.get_slab(collection, embedder_id) {
            for vec in slab.iter_raw_vectors() {
                if sample_vecs.len() >= cap {
                    break;
                }
                sample_vecs.push(vec);
            }
        }
        if sample_vecs.len() >= cap {
            break;
        }
    }

    if sample_vecs.len() < 2 {
        return Ok(AnomalyReport {
            nearest_l2_distance: nearest,
            baseline_mean_l2: 0.0,
            baseline_std_l2: 0.0,
            z_score: 0.0,
            sample_count: sample_vecs.len(),
            is_outlier: false,
        });
    }

    let mut nn_dists = Vec::with_capacity(sample_vecs.len());
    for (i, vi) in sample_vecs.iter().enumerate() {
        let mut min_d = f32::INFINITY;
        for (j, vj) in sample_vecs.iter().enumerate() {
            if i != j {
                let d = l2_distance(vi, vj);
                if d < min_d {
                    min_d = d;
                }
            }
        }
        if min_d.is_finite() {
            nn_dists.push(min_d);
        }
    }

    let n = nn_dists.len() as f32;
    let mean = nn_dists.iter().sum::<f32>() / n;
    let var = nn_dists
        .iter()
        .map(|d| {
            let diff = d - mean;
            diff * diff
        })
        .sum::<f32>()
        / n;
    let std = var.sqrt();
    let denom = std.max(1e-3);
    let z_score = (nearest - mean) / denom;
    let is_outlier = z_score > k_sigma && nearest > mean + 1e-3;

    Ok(AnomalyReport {
        nearest_l2_distance: nearest,
        baseline_mean_l2: mean,
        baseline_std_l2: std,
        z_score,
        sample_count: sample_vecs.len(),
        is_outlier,
    })
}

#[cfg(test)]
mod cap_tests {
    use super::*;
    use crate::{BlockDraft, Db, DbOptions, WdbxError};

    #[test]
    fn an_oversized_sample_k_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), DbOptions::default()).unwrap();
        db.put_block(BlockDraft::simple("c", "x", 1)).unwrap();
        let r = db.detect_anomaly("c", "e", &[0.0, 1.0], 100_000_000, 3.0);
        assert!(matches!(r, Err(WdbxError::InvalidArgument(_))), "{r:?}");
        // The cap itself is allowed.
        db.detect_anomaly("c", "e", &[0.0, 1.0], MAX_ANOMALY_SAMPLE_K, 3.0)
            .unwrap();
    }
}
