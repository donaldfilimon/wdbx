//! HNSW (hierarchical navigable small world) approximate nearest-neighbour index.
//!
//! The graph is a materialized view over signed source records: it is never persisted, never part
//! of `index_root_hash`, and can always be rebuilt. A node's level comes from `xxh3(block_id)` and
//! candidates tie-break on node order, so `build` (which inserts in block-id order) produces the
//! same graph (`graph_hash`) for the same vector set. A graph grown by incremental `insert` depends
//! on insertion order, so approximate results may differ slightly between a cache that grew
//! incrementally and one rebuilt from the same snapshot. Exact search is unaffected.

use crate::error::{Result, WdbxError};
use crate::index::{IndexHit, Metric, dot_product, l2_distance, l2_normalize};
use crate::schema::BlockId;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use xxhash_rust::xxh3::xxh3_64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HnswParams {
    /// Max links per node on layers above 0 (layer 0 keeps `2 * m`).
    pub m: usize,
    pub ef_construction: usize,
}

impl Default for HnswParams {
    fn default() -> Self {
        Self {
            m: 16,
            ef_construction: 128,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HnswIndex {
    params: HnswParams,
    metric: Metric,
    dim: usize,
    level_mult: f64,
    ids: Vec<BlockId>,
    vecs: Vec<f32>,
    links: Vec<Vec<Vec<u32>>>,
    by_id: HashMap<BlockId, u32>,
    entry: Option<u32>,
    max_level: usize,
}

/// (distance, node) ordered by distance, then node index, for deterministic heaps.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cand(f32, u32);
impl Eq for Cand {}
impl Ord for Cand {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.total_cmp(&o.0).then(self.1.cmp(&o.1))
    }
}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl HnswIndex {
    pub fn new(dim: usize, metric: Metric, params: HnswParams) -> Self {
        let m = params.m.max(2);
        Self {
            params: HnswParams { m, ..params },
            metric,
            dim,
            level_mult: 1.0 / (m as f64).ln(),
            ids: Vec::new(),
            vecs: Vec::new(),
            links: Vec::new(),
            by_id: HashMap::new(),
            entry: None,
            max_level: 0,
        }
    }

    /// Builds from `items` inserted in block-id order (deterministic).
    pub fn build(
        dim: usize,
        metric: Metric,
        params: HnswParams,
        mut items: Vec<(BlockId, Vec<f32>)>,
    ) -> Result<Self> {
        items.sort_by_key(|a| a.0);
        items.dedup_by(|a, b| a.0 == b.0);
        let mut idx = Self::new(dim, metric, params);
        for (id, v) in &items {
            idx.insert(*id, v)?;
        }
        Ok(idx)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn dim(&self) -> usize {
        self.dim
    }

    pub fn contains(&self, id: &BlockId) -> bool {
        self.by_id.contains_key(id)
    }

    /// Inserts `id`. A repeated id is ignored.
    pub fn insert(&mut self, id: BlockId, vector: &[f32]) -> Result<()> {
        if vector.len() != self.dim {
            return Err(WdbxError::DimensionMismatch {
                expected: self.dim,
                actual: vector.len(),
            });
        }
        if self.by_id.contains_key(&id) {
            return Ok(());
        }
        let v = self.prepare(vector);
        let node = self.ids.len() as u32;
        let level = self.level_for(&id);
        self.ids.push(id);
        self.vecs.extend_from_slice(&v);
        self.links.push(vec![Vec::new(); level + 1]);
        self.by_id.insert(id, node);

        let Some(mut ep) = self.entry else {
            self.entry = Some(node);
            self.max_level = level;
            return Ok(());
        };

        for layer in (level + 1..=self.max_level).rev() {
            ep = self.greedy(&v, ep, layer);
        }
        let mut eps = vec![ep];
        for layer in (0..=level.min(self.max_level)).rev() {
            let found = self.search_layer(&v, &eps, self.params.ef_construction, layer);
            let cap = self.cap(layer);
            let chosen = self.select(&found, cap);
            self.links[node as usize][layer] = chosen.clone();
            for &nb in &chosen {
                self.links[nb as usize][layer].push(node);
                if self.links[nb as usize][layer].len() > cap {
                    self.prune(nb, layer, cap);
                }
            }
            eps = found.iter().map(|c| c.1).collect();
        }
        if level > self.max_level {
            self.max_level = level;
            self.entry = Some(node);
        }
        Ok(())
    }

    /// Top-`k` approximate neighbours among nodes accepted by `keep`, searching with beam `ef`.
    pub fn search(
        &self,
        query: &[f32],
        k: usize,
        ef: usize,
        keep: impl Fn(&BlockId) -> bool,
    ) -> Result<Vec<IndexHit>> {
        if query.len() != self.dim {
            return Err(WdbxError::DimensionMismatch {
                expected: self.dim,
                actual: query.len(),
            });
        }
        let Some(mut ep) = self.entry else {
            return Ok(Vec::new());
        };
        if k == 0 {
            return Ok(Vec::new());
        }
        let q = self.prepare(query);
        for layer in (1..=self.max_level).rev() {
            ep = self.greedy(&q, ep, layer);
        }
        let found = self.search_layer(&q, &[ep], ef.max(k), 0);
        let mut hits: Vec<IndexHit> = found
            .into_iter()
            .filter(|c| keep(&self.ids[c.1 as usize]))
            .map(|c| IndexHit {
                block_id: self.ids[c.1 as usize],
                score: self.report(&q, c),
            })
            .collect();
        match self.metric {
            Metric::Cosine => hits.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then_with(|| a.block_id.cmp(&b.block_id))
            }),
            Metric::L2 => hits.sort_by(|a, b| {
                a.score
                    .total_cmp(&b.score)
                    .then_with(|| a.block_id.cmp(&b.block_id))
            }),
        }
        hits.truncate(k);
        Ok(hits)
    }

    /// SHA-256 over node ids, levels and adjacency: equal hashes mean identical graphs.
    pub fn graph_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update((self.dim as u64).to_le_bytes());
        h.update([matches!(self.metric, Metric::L2) as u8]);
        h.update(self.entry.map(|e| e as i64).unwrap_or(-1).to_le_bytes());
        for (i, id) in self.ids.iter().enumerate() {
            h.update(id);
            h.update((self.links[i].len() as u32).to_le_bytes());
            for layer in &self.links[i] {
                h.update((layer.len() as u32).to_le_bytes());
                for n in layer {
                    h.update(n.to_le_bytes());
                }
            }
        }
        h.finalize().into()
    }

    fn prepare(&self, v: &[f32]) -> Vec<f32> {
        match self.metric {
            Metric::Cosine => l2_normalize(v),
            Metric::L2 => v.to_vec(),
        }
    }

    fn vec_of(&self, n: u32) -> &[f32] {
        let s = n as usize * self.dim;
        &self.vecs[s..s + self.dim]
    }

    fn dist(&self, q: &[f32], n: u32) -> f32 {
        let v = self.vec_of(n);
        match self.metric {
            Metric::Cosine => 1.0 - dot_product(q, v),
            Metric::L2 => l2_distance(q, v),
        }
    }

    fn report(&self, q: &[f32], c: Cand) -> f32 {
        match self.metric {
            Metric::Cosine => dot_product(q, self.vec_of(c.1)),
            Metric::L2 => c.0,
        }
    }

    fn cap(&self, layer: usize) -> usize {
        if layer == 0 {
            self.params.m * 2
        } else {
            self.params.m
        }
    }

    fn level_for(&self, id: &BlockId) -> usize {
        let h = xxh3_64(id);
        // Uniform in (0, 1]: 53 high bits, offset so ln never sees zero.
        let u = ((h >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        ((-u.ln()) * self.level_mult).floor().min(16.0) as usize
    }

    fn greedy(&self, q: &[f32], mut ep: u32, layer: usize) -> u32 {
        let mut best = self.dist(q, ep);
        loop {
            let mut moved = false;
            for &nb in &self.links[ep as usize][layer] {
                let d = self.dist(q, nb);
                if Cand(d, nb) < Cand(best, ep) {
                    best = d;
                    ep = nb;
                    moved = true;
                }
            }
            if !moved {
                return ep;
            }
        }
    }

    /// Beam search on one layer; returns up to `ef` candidates sorted nearest first.
    fn search_layer(&self, q: &[f32], eps: &[u32], ef: usize, layer: usize) -> Vec<Cand> {
        let mut visited: HashSet<u32> =
            HashSet::with_capacity(ef.min(self.ids.len()).saturating_mul(4));
        let mut frontier: BinaryHeap<std::cmp::Reverse<Cand>> = BinaryHeap::new();
        let mut best: BinaryHeap<Cand> = BinaryHeap::new();
        for &e in eps {
            if visited.insert(e) {
                let c = Cand(self.dist(q, e), e);
                frontier.push(std::cmp::Reverse(c));
                best.push(c);
                if best.len() > ef {
                    best.pop();
                }
            }
        }
        while let Some(std::cmp::Reverse(c)) = frontier.pop() {
            if let Some(worst) = best.peek()
                && best.len() >= ef
                && c > *worst
            {
                break;
            }
            for &nb in &self.links[c.1 as usize][layer] {
                if !visited.insert(nb) {
                    continue;
                }
                let n = Cand(self.dist(q, nb), nb);
                let admit = best.len() < ef || best.peek().is_some_and(|w| n < *w);
                if admit {
                    frontier.push(std::cmp::Reverse(n));
                    best.push(n);
                    if best.len() > ef {
                        best.pop();
                    }
                }
            }
        }
        let mut out = best.into_vec();
        out.sort();
        out
    }

    /// Neighbour-selection heuristic (HNSW paper, Alg. 4) with pruned-candidate backfill.
    fn select(&self, cands: &[Cand], cap: usize) -> Vec<u32> {
        let mut chosen: Vec<u32> = Vec::with_capacity(cap);
        let mut pruned: Vec<u32> = Vec::new();
        for c in cands {
            if chosen.len() >= cap {
                break;
            }
            let v = self.vec_of(c.1);
            let diverse = chosen.iter().all(|&r| self.dist(v, r) > c.0);
            if diverse {
                chosen.push(c.1);
            } else {
                pruned.push(c.1);
            }
        }
        for p in pruned {
            if chosen.len() >= cap {
                break;
            }
            chosen.push(p);
        }
        chosen
    }

    fn prune(&mut self, node: u32, layer: usize, cap: usize) {
        let base = self.vec_of(node).to_vec();
        let mut cands: Vec<Cand> = self.links[node as usize][layer]
            .iter()
            .map(|&n| Cand(self.dist(&base, n), n))
            .collect();
        cands.sort();
        cands.dedup_by(|a, b| a.1 == b.1);
        self.links[node as usize][layer] = self.select(&cands, cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(i: u32) -> BlockId {
        let mut b = [0u8; 32];
        b[..4].copy_from_slice(&i.to_be_bytes());
        b[4..12].copy_from_slice(&xxh3_64(&i.to_le_bytes()).to_le_bytes());
        b
    }

    fn clustered(n: u32, dim: usize) -> Vec<(BlockId, Vec<f32>)> {
        (0..n)
            .map(|i| {
                let c = (i % 8) as f32;
                let v = (0..dim)
                    .map(|d| {
                        let h = xxh3_64(&[i.to_le_bytes(), (d as u32).to_le_bytes()].concat());
                        let noise = (h % 1000) as f32 / 1000.0 - 0.5;
                        if d % 8 == c as usize {
                            4.0 + noise
                        } else {
                            noise
                        }
                    })
                    .collect();
                (id(i), v)
            })
            .collect()
    }

    fn exact(items: &[(BlockId, Vec<f32>)], q: &[f32], metric: Metric, k: usize) -> Vec<BlockId> {
        let qn = l2_normalize(q);
        let mut s: Vec<(f32, BlockId)> = items
            .iter()
            .map(|(i, v)| match metric {
                Metric::Cosine => (-dot_product(&qn, &l2_normalize(v)), *i),
                Metric::L2 => (l2_distance(q, v), *i),
            })
            .collect();
        s.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        s.into_iter().take(k).map(|x| x.1).collect()
    }

    fn recall(metric: Metric, n: u32, dim: usize, queries: u32) -> f64 {
        let items = clustered(n, dim);
        let idx = HnswIndex::build(dim, metric, HnswParams::default(), items.clone()).unwrap();
        let mut found = 0usize;
        for qi in 0..queries {
            let q = &clustered(n + 1 + qi, dim)[(n + qi) as usize].1;
            let truth: HashSet<BlockId> = exact(&items, q, metric, 10).into_iter().collect();
            let got = idx.search(q, 10, 64, |_| true).unwrap();
            found += got.iter().filter(|h| truth.contains(&h.block_id)).count();
        }
        found as f64 / (queries as f64 * 10.0)
    }

    #[test]
    fn recall_at_10_is_high_on_clustered_data() {
        for metric in [Metric::Cosine, Metric::L2] {
            let r = recall(metric, 2000, 64, 50);
            assert!(r >= 0.95, "{metric:?} recall@10 = {r}");
        }
    }

    #[test]
    fn same_inputs_build_the_same_graph_regardless_of_input_order() {
        let items = clustered(500, 16);
        let mut rev = items.clone();
        rev.reverse();
        let a = HnswIndex::build(16, Metric::Cosine, HnswParams::default(), items).unwrap();
        let b = HnswIndex::build(16, Metric::Cosine, HnswParams::default(), rev).unwrap();
        assert_eq!(a.graph_hash(), b.graph_hash());
    }

    #[test]
    fn filter_hides_deleted_nodes_and_dimension_is_checked() {
        let items = clustered(300, 8);
        let idx = HnswIndex::build(8, Metric::L2, HnswParams::default(), items.clone()).unwrap();
        let q = items[5].1.clone();
        let top = idx.search(&q, 1, 32, |_| true).unwrap();
        assert_eq!(top[0].block_id, items[5].0);
        let hidden = idx.search(&q, 1, 32, |b| *b != items[5].0).unwrap();
        assert_ne!(hidden[0].block_id, items[5].0);
        assert!(matches!(
            idx.search(&[0.0; 3], 1, 8, |_| true),
            Err(WdbxError::DimensionMismatch { .. })
        ));
    }

    #[test]
    #[ignore]
    fn recall_at_10_on_10k_by_384() {
        let r = recall(Metric::Cosine, 10_000, 384, 100);
        assert!(r >= 0.95, "recall@10 = {r}");
    }
}
