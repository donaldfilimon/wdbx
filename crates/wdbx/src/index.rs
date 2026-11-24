//! Pluggable vector index trait and rebuildable chunked exact-slab index.

use crate::error::{Result, WdbxError};
use crate::schema::BlockId;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

pub const FROZEN_CHUNK_CAP: usize = 1024;
pub const TAIL_CHUNK_CAP: usize = 32;
const LOC_BUCKETS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Metric {
    Cosine,
    L2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexHit {
    pub block_id: BlockId,
    pub score: f32, // Higher is better for Cosine; lower is better for L2
}

pub trait VectorIndex: Send + Sync {
    fn insert(
        &mut self,
        collection: &str,
        embedder_id: &str,
        block_id: BlockId,
        vector: &[f32],
    ) -> Result<()>;

    fn remove(&mut self, collection: &str, embedder_id: &str, block_id: &BlockId);

    fn search_slab(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>>;
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SlabKey {
    collection: String,
    embedder_id: String,
}

#[derive(Debug, Clone)]
struct VectorChunk {
    dim: usize,
    ids: Vec<BlockId>,
    norm_data: Vec<f32>, // L2-normalized row-major for fast Cosine dot product
    raw_data: Vec<f32>,  // Raw row-major for exact L2 distance
}

impl VectorChunk {
    fn with_capacity(dim: usize, cap: usize) -> Self {
        Self {
            dim,
            ids: Vec::with_capacity(cap),
            norm_data: Vec::with_capacity(cap * dim),
            raw_data: Vec::with_capacity(cap * dim),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.ids.len()
    }

    #[inline]
    fn push(&mut self, id: BlockId, norm: &[f32], raw: &[f32]) {
        self.ids.push(id);
        self.norm_data.extend_from_slice(norm);
        self.raw_data.extend_from_slice(raw);
    }

    #[inline]
    fn overwrite_row(&mut self, row: usize, norm: &[f32], raw: &[f32]) {
        let start = row * self.dim;
        let end = start + self.dim;
        self.norm_data[start..end].copy_from_slice(norm);
        self.raw_data[start..end].copy_from_slice(raw);
    }

    #[inline]
    fn swap_row(&mut self, dst_row: usize, src_row: usize) {
        self.ids[dst_row] = self.ids[src_row];
        let dst = dst_row * self.dim;
        let src = src_row * self.dim;
        for d in 0..self.dim {
            self.norm_data[dst + d] = self.norm_data[src + d];
            self.raw_data[dst + d] = self.raw_data[src + d];
        }
    }

    #[inline]
    fn pop(&mut self) {
        self.ids.pop();
        let new_len = self.ids.len() * self.dim;
        self.norm_data.truncate(new_len);
        self.raw_data.truncate(new_len);
    }

    #[inline]
    fn norm_row(&self, row: usize) -> &[f32] {
        let start = row * self.dim;
        &self.norm_data[start..start + self.dim]
    }

    #[inline]
    fn raw_row(&self, row: usize) -> &[f32] {
        let start = row * self.dim;
        &self.raw_data[start..start + self.dim]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VecLoc {
    Frozen { chunk: usize, row: usize },
    Staging { chunk: usize, row: usize },
    Tail { row: usize },
}

#[derive(Debug, Clone)]
pub struct VectorSlab {
    pub dim: usize,
    frozen_chunks: Vec<Option<Arc<VectorChunk>>>,
    frozen_tombstones: Vec<Option<Arc<[u64; 16]>>>,
    frozen_dead: Vec<usize>,
    staging_chunks: Vec<Option<Arc<VectorChunk>>>,
    staging_tombstones: Vec<Option<Arc<u64>>>,
    staging_dead: Vec<usize>,
    tail: VectorChunk,
    id_to_loc: [Option<Arc<BTreeMap<BlockId, VecLoc>>>; LOC_BUCKETS],
    live_count: usize,
}

impl VectorSlab {
    fn new(dim: usize) -> Self {
        Self {
            dim,
            frozen_chunks: Vec::new(),
            frozen_tombstones: Vec::new(),
            frozen_dead: Vec::new(),
            staging_chunks: Vec::new(),
            staging_tombstones: Vec::new(),
            staging_dead: Vec::new(),
            tail: VectorChunk::with_capacity(dim, TAIL_CHUNK_CAP),
            id_to_loc: std::array::from_fn(|_| None),
            live_count: 0,
        }
    }

    #[inline]
    fn get_loc(&self, block_id: &BlockId) -> Option<VecLoc> {
        let bucket = block_id[0] as usize;
        self.id_to_loc[bucket]
            .as_ref()
            .and_then(|m| m.get(block_id).copied())
    }

    #[inline]
    fn set_loc(&mut self, block_id: BlockId, loc: VecLoc) {
        let bucket = block_id[0] as usize;
        let arc_map = self.id_to_loc[bucket].get_or_insert_with(|| Arc::new(BTreeMap::new()));
        Arc::make_mut(arc_map).insert(block_id, loc);
    }

    fn mark_tombstone(&mut self, loc: VecLoc) {
        match loc {
            VecLoc::Frozen { chunk, row } => {
                let word = row / 64;
                let bit = 1u64 << (row % 64);
                let mask =
                    self.frozen_tombstones[chunk].get_or_insert_with(|| Arc::new([0u64; 16]));
                let arr = Arc::make_mut(mask);
                if (arr[word] & bit) == 0 {
                    arr[word] |= bit;
                    self.frozen_dead[chunk] += 1;
                }
                if let Some(c) = &self.frozen_chunks[chunk]
                    && self.frozen_dead[chunk] >= c.len()
                {
                    self.frozen_chunks[chunk] = None;
                    self.frozen_tombstones[chunk] = None;
                }
            }
            VecLoc::Staging { chunk, row } => {
                let bit = 1u64 << row;
                let mask = self.staging_tombstones[chunk].get_or_insert_with(|| Arc::new(0u64));
                let word = Arc::make_mut(mask);
                if (*word & bit) == 0 {
                    *word |= bit;
                    self.staging_dead[chunk] += 1;
                }
                if let Some(c) = &self.staging_chunks[chunk]
                    && self.staging_dead[chunk] >= c.len()
                {
                    self.staging_chunks[chunk] = None;
                    self.staging_tombstones[chunk] = None;
                }
            }
            VecLoc::Tail { .. } => {}
        }
    }

    fn promote_tail(&mut self) {
        if self.tail.len() == 0 {
            return;
        }
        let promoted = std::mem::replace(
            &mut self.tail,
            VectorChunk::with_capacity(self.dim, TAIL_CHUNK_CAP),
        );
        let chunk_idx = self.staging_chunks.len();
        for (row, &id) in promoted.ids.iter().enumerate() {
            self.set_loc(
                id,
                VecLoc::Staging {
                    chunk: chunk_idx,
                    row,
                },
            );
        }
        self.staging_chunks.push(Some(Arc::new(promoted)));
        self.staging_tombstones.push(None);
        self.staging_dead.push(0);

        let staging_live: usize = self
            .staging_chunks
            .iter()
            .enumerate()
            .map(|(i, c)| c.as_ref().map_or(0, |ch| ch.len() - self.staging_dead[i]))
            .sum();

        if staging_live >= FROZEN_CHUNK_CAP || self.staging_chunks.len() >= 32 {
            if staging_live == 0 {
                self.staging_chunks.clear();
                self.staging_tombstones.clear();
                self.staging_dead.clear();
                return;
            }
            let staging_chunks = std::mem::take(&mut self.staging_chunks);
            let staging_tombstones = std::mem::take(&mut self.staging_tombstones);
            self.staging_dead.clear();

            let frozen_idx = self.frozen_chunks.len();
            let mut frozen = VectorChunk::with_capacity(self.dim, staging_live);
            for (c_idx, maybe_chunk) in staging_chunks.iter().enumerate() {
                let Some(ch) = maybe_chunk else {
                    continue;
                };
                let mask = staging_tombstones[c_idx].as_deref().copied().unwrap_or(0);
                for (r, &id) in ch.ids.iter().enumerate() {
                    if (mask & (1u64 << r)) != 0 {
                        continue;
                    }
                    let new_row = frozen.len();
                    frozen.push(id, ch.norm_row(r), ch.raw_row(r));
                    self.set_loc(
                        id,
                        VecLoc::Frozen {
                            chunk: frozen_idx,
                            row: new_row,
                        },
                    );
                }
            }
            self.frozen_chunks.push(Some(Arc::new(frozen)));
            self.frozen_tombstones.push(None);
            self.frozen_dead.push(0);
        }
    }

    fn upsert(&mut self, block_id: BlockId, vec: &[f32]) -> Result<()> {
        if vec.len() != self.dim {
            return Err(WdbxError::DimensionMismatch {
                expected: self.dim,
                actual: vec.len(),
            });
        }
        let normalized = l2_normalize(vec);
        let existing = self.get_loc(&block_id);
        match existing {
            Some(VecLoc::Tail { row }) => {
                self.tail.overwrite_row(row, &normalized, vec);
                return Ok(());
            }
            Some(other) => {
                self.mark_tombstone(other);
            }
            None => {
                self.live_count += 1;
            }
        }
        let row = self.tail.len();
        self.tail.push(block_id, &normalized, vec);
        self.set_loc(block_id, VecLoc::Tail { row });
        if self.tail.len() >= TAIL_CHUNK_CAP {
            self.promote_tail();
        }
        Ok(())
    }

    fn remove(&mut self, block_id: &BlockId) {
        let bucket = block_id[0] as usize;
        let loc = {
            let Some(arc_map) = self.id_to_loc[bucket].as_mut() else {
                return;
            };
            let map = Arc::make_mut(arc_map);
            let removed = map.remove(block_id);
            if map.is_empty() {
                self.id_to_loc[bucket] = None;
            }
            removed
        };
        let Some(loc) = loc else {
            return;
        };
        self.live_count -= 1;
        match loc {
            VecLoc::Tail { row } => {
                let last = self.tail.len() - 1;
                if row != last {
                    let last_id = self.tail.ids[last];
                    self.tail.swap_row(row, last);
                    self.set_loc(last_id, VecLoc::Tail { row });
                }
                self.tail.pop();
            }
            other => self.mark_tombstone(other),
        }
    }

    pub fn iter_raw_vectors(&self) -> impl Iterator<Item = &[f32]> {
        let frozen_iter = self
            .frozen_chunks
            .iter()
            .enumerate()
            .flat_map(|(c, maybe)| {
                let tomb = self.frozen_tombstones[c].as_deref();
                maybe.iter().flat_map(move |ch| {
                    (0..ch.len()).filter_map(move |r| {
                        if let Some(mask) = tomb
                            && (mask[r / 64] & (1u64 << (r % 64))) != 0
                        {
                            return None;
                        }
                        Some(ch.raw_row(r))
                    })
                })
            });
        let staging_iter = self
            .staging_chunks
            .iter()
            .enumerate()
            .flat_map(|(c, maybe)| {
                let tomb = self.staging_tombstones[c].as_deref().copied().unwrap_or(0);
                maybe.iter().flat_map(move |ch| {
                    (0..ch.len()).filter_map(move |r| {
                        if (tomb & (1u64 << r)) != 0 {
                            return None;
                        }
                        Some(ch.raw_row(r))
                    })
                })
            });
        let tail_iter = (0..self.tail.len()).map(|r| self.tail.raw_row(r));
        frozen_iter.chain(staging_iter).chain(tail_iter)
    }

    pub fn len(&self) -> usize {
        self.live_count
    }

    pub fn is_empty(&self) -> bool {
        self.live_count == 0
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExactSlabIndex {
    slabs: BTreeMap<SlabKey, Arc<VectorSlab>>,
}

impl ExactSlabIndex {
    pub fn get_slab(&self, collection: &str, embedder_id: &str) -> Option<&VectorSlab> {
        self.slabs
            .get(&SlabKey {
                collection: collection.to_owned(),
                embedder_id: embedder_id.to_owned(),
            })
            .map(|s| s.as_ref())
    }

    pub fn total_vectors(&self) -> usize {
        self.slabs.values().map(|s| s.len()).sum()
    }
}

#[derive(Debug, Clone, Copy)]
struct CosineCand {
    score: f32,
    block_id: BlockId,
}

impl PartialEq for CosineCand {
    fn eq(&self, other: &Self) -> bool {
        self.block_id == other.block_id && self.score.to_bits() == other.score.to_bits()
    }
}
impl Eq for CosineCand {}

// Max-heap ordering puts the WORST candidate (smallest score, or largest block_id on tie) at top.
impl Ord for CosineCand {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.block_id.cmp(&other.block_id))
    }
}
impl PartialOrd for CosineCand {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Copy)]
struct L2Cand {
    dist: f32,
    block_id: BlockId,
}

impl PartialEq for L2Cand {
    fn eq(&self, other: &Self) -> bool {
        self.block_id == other.block_id && self.dist.to_bits() == other.dist.to_bits()
    }
}
impl Eq for L2Cand {}

// Max-heap ordering puts the WORST candidate (largest distance, or largest block_id on tie) at top.
impl Ord for L2Cand {
    fn cmp(&self, other: &Self) -> Ordering {
        self.dist
            .total_cmp(&other.dist)
            .then_with(|| self.block_id.cmp(&other.block_id))
    }
}
impl PartialOrd for L2Cand {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[inline]
fn push_top_k<T: Ord>(heap: &mut BinaryHeap<T>, k: usize, item: T) {
    if heap.len() < k {
        heap.push(item);
    } else if let Some(worst) = heap.peek()
        && item < *worst
    {
        heap.pop();
        heap.push(item);
    }
}

impl VectorIndex for ExactSlabIndex {
    fn insert(
        &mut self,
        collection: &str,
        embedder_id: &str,
        block_id: BlockId,
        vector: &[f32],
    ) -> Result<()> {
        if vector.is_empty() {
            return Err(WdbxError::InvalidArgument("empty vector".into()));
        }
        let key = SlabKey {
            collection: collection.to_owned(),
            embedder_id: embedder_id.to_owned(),
        };
        let slab_arc = self
            .slabs
            .entry(key)
            .or_insert_with(|| Arc::new(VectorSlab::new(vector.len())));
        Arc::make_mut(slab_arc).upsert(block_id, vector)
    }

    fn remove(&mut self, collection: &str, embedder_id: &str, block_id: &BlockId) {
        let key = SlabKey {
            collection: collection.to_owned(),
            embedder_id: embedder_id.to_owned(),
        };
        if let Some(slab_arc) = self.slabs.get_mut(&key) {
            let slab = Arc::make_mut(slab_arc);
            slab.remove(block_id);
            if slab.is_empty() {
                self.slabs.remove(&key);
            }
        }
    }

    fn search_slab(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>> {
        if k == 0 {
            return Ok(Vec::new());
        }
        let Some(slab) = self.get_slab(collection, embedder_id) else {
            return Ok(Vec::new());
        };
        if query.len() != slab.dim {
            return Err(WdbxError::DimensionMismatch {
                expected: slab.dim,
                actual: query.len(),
            });
        }
        let dim = slab.dim;
        let cap = k.min(slab.len());
        match metric {
            Metric::Cosine => {
                let qn = l2_normalize(query);
                let mut heap: BinaryHeap<CosineCand> = BinaryHeap::with_capacity(cap + 1);

                for (c_idx, maybe) in slab.frozen_chunks.iter().enumerate() {
                    let Some(ch) = maybe else {
                        continue;
                    };
                    if let Some(mask) = &slab.frozen_tombstones[c_idx] {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            if (mask[r / 64] & (1u64 << (r % 64))) != 0 {
                                continue;
                            }
                            let score = dot_product(&qn, &ch.norm_data[r * dim..(r + 1) * dim]);
                            push_top_k(
                                &mut heap,
                                k,
                                CosineCand {
                                    score,
                                    block_id: id,
                                },
                            );
                        }
                    } else {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            let score = dot_product(&qn, &ch.norm_data[r * dim..(r + 1) * dim]);
                            push_top_k(
                                &mut heap,
                                k,
                                CosineCand {
                                    score,
                                    block_id: id,
                                },
                            );
                        }
                    }
                }

                for (c_idx, maybe) in slab.staging_chunks.iter().enumerate() {
                    let Some(ch) = maybe else {
                        continue;
                    };
                    if let Some(mask) = slab.staging_tombstones[c_idx].as_deref().copied() {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            if (mask & (1u64 << r)) != 0 {
                                continue;
                            }
                            let score = dot_product(&qn, &ch.norm_data[r * dim..(r + 1) * dim]);
                            push_top_k(
                                &mut heap,
                                k,
                                CosineCand {
                                    score,
                                    block_id: id,
                                },
                            );
                        }
                    } else {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            let score = dot_product(&qn, &ch.norm_data[r * dim..(r + 1) * dim]);
                            push_top_k(
                                &mut heap,
                                k,
                                CosineCand {
                                    score,
                                    block_id: id,
                                },
                            );
                        }
                    }
                }

                for (r, &id) in slab.tail.ids.iter().enumerate() {
                    let score = dot_product(&qn, &slab.tail.norm_data[r * dim..(r + 1) * dim]);
                    push_top_k(
                        &mut heap,
                        k,
                        CosineCand {
                            score,
                            block_id: id,
                        },
                    );
                }

                Ok(heap
                    .into_sorted_vec()
                    .into_iter()
                    .map(|c| IndexHit {
                        block_id: c.block_id,
                        score: c.score,
                    })
                    .collect())
            }
            Metric::L2 => {
                let mut heap: BinaryHeap<L2Cand> = BinaryHeap::with_capacity(cap + 1);

                for (c_idx, maybe) in slab.frozen_chunks.iter().enumerate() {
                    let Some(ch) = maybe else {
                        continue;
                    };
                    if let Some(mask) = &slab.frozen_tombstones[c_idx] {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            if (mask[r / 64] & (1u64 << (r % 64))) != 0 {
                                continue;
                            }
                            let dist = l2_distance(query, &ch.raw_data[r * dim..(r + 1) * dim]);
                            push_top_k(&mut heap, k, L2Cand { dist, block_id: id });
                        }
                    } else {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            let dist = l2_distance(query, &ch.raw_data[r * dim..(r + 1) * dim]);
                            push_top_k(&mut heap, k, L2Cand { dist, block_id: id });
                        }
                    }
                }

                for (c_idx, maybe) in slab.staging_chunks.iter().enumerate() {
                    let Some(ch) = maybe else {
                        continue;
                    };
                    if let Some(mask) = slab.staging_tombstones[c_idx].as_deref().copied() {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            if (mask & (1u64 << r)) != 0 {
                                continue;
                            }
                            let dist = l2_distance(query, &ch.raw_data[r * dim..(r + 1) * dim]);
                            push_top_k(&mut heap, k, L2Cand { dist, block_id: id });
                        }
                    } else {
                        for (r, &id) in ch.ids.iter().enumerate() {
                            let dist = l2_distance(query, &ch.raw_data[r * dim..(r + 1) * dim]);
                            push_top_k(&mut heap, k, L2Cand { dist, block_id: id });
                        }
                    }
                }

                for (r, &id) in slab.tail.ids.iter().enumerate() {
                    let dist = l2_distance(query, &slab.tail.raw_data[r * dim..(r + 1) * dim]);
                    push_top_k(&mut heap, k, L2Cand { dist, block_id: id });
                }

                Ok(heap
                    .into_sorted_vec()
                    .into_iter()
                    .map(|c| IndexHit {
                        block_id: c.block_id,
                        score: c.dist,
                    })
                    .collect())
            }
        }
    }
}

pub fn l2_normalize(v: &[f32]) -> Vec<f32> {
    let norm_sq = dot_product(v, v);
    let norm = norm_sq.sqrt();
    if norm <= 1e-12 {
        vec![0.0; v.len()]
    } else {
        let inv = 1.0 / norm;
        v.iter().map(|x| x * inv).collect()
    }
}

#[inline]
pub fn dot_product(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let mut s4 = 0.0f32;
    let mut s5 = 0.0f32;
    let mut s6 = 0.0f32;
    let mut s7 = 0.0f32;
    let (ca, ra) = a[..n].as_chunks::<8>();
    let (cb, rb) = b[..n].as_chunks::<8>();
    for (xa, xb) in ca.iter().zip(cb.iter()) {
        s0 += xa[0] * xb[0];
        s1 += xa[1] * xb[1];
        s2 += xa[2] * xb[2];
        s3 += xa[3] * xb[3];
        s4 += xa[4] * xb[4];
        s5 += xa[5] * xb[5];
        s6 += xa[6] * xb[6];
        s7 += xa[7] * xb[7];
    }
    let mut rem = 0.0f32;
    for (&x, &y) in ra.iter().zip(rb.iter()) {
        rem += x * y;
    }
    ((s0 + s4) + (s1 + s5)) + ((s2 + s6) + (s3 + s7)) + rem
}

#[inline]
pub fn l2_distance(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;
    let mut s4 = 0.0f32;
    let mut s5 = 0.0f32;
    let mut s6 = 0.0f32;
    let mut s7 = 0.0f32;
    let (ca, ra) = a[..n].as_chunks::<8>();
    let (cb, rb) = b[..n].as_chunks::<8>();
    for (xa, xb) in ca.iter().zip(cb.iter()) {
        let d0 = xa[0] - xb[0];
        let d1 = xa[1] - xb[1];
        let d2 = xa[2] - xb[2];
        let d3 = xa[3] - xb[3];
        let d4 = xa[4] - xb[4];
        let d5 = xa[5] - xb[5];
        let d6 = xa[6] - xb[6];
        let d7 = xa[7] - xb[7];
        s0 += d0 * d0;
        s1 += d1 * d1;
        s2 += d2 * d2;
        s3 += d3 * d3;
        s4 += d4 * d4;
        s5 += d5 * d5;
        s6 += d6 * d6;
        s7 += d7 * d7;
    }
    let mut rem = 0.0f32;
    for (&x, &y) in ra.iter().zip(rb.iter()) {
        let d = x - y;
        rem += d * d;
    }
    (((s0 + s4) + (s1 + s5)) + ((s2 + s6) + (s3 + s7)) + rem).sqrt()
}
