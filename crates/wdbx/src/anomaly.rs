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
