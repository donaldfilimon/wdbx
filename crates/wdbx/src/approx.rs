//! Approximate search: per-(collection, embedder, metric) HNSW graphs cached by `Db` and kept in
//! step with the WAL. Inserts are applied incrementally; deletes are filtered at query time; any
//! rewind touching the key (or too many dead nodes) triggers a deterministic full rebuild from the
//! snapshot. The cache is a materialized view, never persisted.

use crate::cbor::from_canonical_bytes;
use crate::error::Result;
use crate::hnsw::{HnswIndex, HnswParams};
use crate::index::{IndexHit, Metric};
use crate::schema::{BlockId, WDBXBlock, WalPayload, WalRecord};
use crate::shard::Snapshot;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// How a vector query is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SearchMode {
    /// Exact parallel scan (the default; matches `index_root_hash` semantics).
    #[default]
    Exact,
    /// HNSW graph search with beam width `ef` (raise it for recall, lower it for speed).
    Approx { ef: usize },
}

type Key = (String, String, Metric);

/// Upper bound on the beam width a caller may request (protects the server from huge `ef`).
pub const MAX_EF: usize = 4096;
/// Graphs kept at once; the least recently used is evicted beyond this.
pub const MAX_CACHED_GRAPHS: usize = 64;

struct Entry {
    seq: u64,
    index: Option<HnswIndex>,
    dead: HashSet<BlockId>,
}

struct Slot {
    entry: Arc<Mutex<Entry>>,
    last_used: u64,
}

/// Graph cache. The map lock is held only to find or create a key's slot; building, refreshing and
/// searching a graph take that key's own lock, so work on one key never blocks another.
#[derive(Default)]
pub(crate) struct ApproxCache {
    slots: Mutex<HashMap<Key, Slot>>,
    clock: std::sync::atomic::AtomicU64,
}

fn embedder_of(b: &WDBXBlock) -> &str {
    b.state_summary.embedder_id.as_deref().unwrap_or("default")
}

fn vectors_for(snap: &Snapshot, collection: &str, embedder: &str) -> Vec<(BlockId, Vec<f32>)> {
    snap.list_collection(collection)
        .into_iter()
        .filter(|b| embedder_of(b) == embedder)
        .filter_map(|b| {
            b.state_summary
                .reservoir_embedding
                .as_ref()
                .map(|v| (b.block_id, v.clone()))
        })
        .collect()
}

impl ApproxCache {
    fn slot(&self, key: Key) -> Arc<Mutex<Entry>> {
        let tick = self
            .clock
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut slots = self.slots.lock().unwrap();
        if !slots.contains_key(&key)
            && slots.len() >= MAX_CACHED_GRAPHS
            && let Some(oldest) = slots
                .iter()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(k, _)| k.clone())
        {
            slots.remove(&oldest);
        }
        let slot = slots.entry(key).or_insert_with(|| Slot {
            entry: Arc::new(Mutex::new(Entry {
                seq: 0,
                index: None,
                dead: HashSet::new(),
            })),
            last_used: tick,
        });
        slot.last_used = tick;
        slot.entry.clone()
    }

    /// Answers an approximate query against `snap`. `records_after(seq)` must return the WAL
    /// records with seq in `(seq, snap.seq]`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn search(
        &self,
        snap: &Snapshot,
        records_after: impl Fn(u64) -> Vec<WalRecord>,
        collection: &str,
        embedder: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
        ef: usize,
    ) -> Result<Vec<IndexHit>> {
        let ef = ef.clamp(1, MAX_EF);
        let slot = self.slot((collection.to_owned(), embedder.to_owned(), metric));
        let mut e = slot.lock().unwrap();

        let stale = match &e.index {
            None => true,
            Some(_) if e.seq == snap.seq => false,
            Some(_) if e.seq > snap.seq => true,
            Some(_) => {
                let recs = records_after(e.seq);
                !apply_delta(&mut e, &recs, collection, embedder)?
            }
        };
        if stale {
            let items = vectors_for(snap, collection, embedder);
            e.dead.clear();
            e.index = match items.first().map(|(_, v)| v.len()) {
                Some(dim) => Some(HnswIndex::build(dim, metric, HnswParams::default(), items)?),
                None => None,
            };
        }
        e.seq = snap.seq;
        let Some(index) = &e.index else {
            return Ok(Vec::new());
        };
        let dead = &e.dead;
        // Deleted nodes stay in the graph until a rebuild and are filtered out of the results, so
        // they can crowd the live ones out of the beam. Start with room for the dead nodes
        // (capped, as before, so the common case stays cheap) and widen only while there are too
        // few live hits and the beam does not yet cover the graph. Dead nodes are at most a
        // quarter of the graph (a rebuild happens past that), so the widening is bounded.
        let want = k.min(index.len().saturating_sub(dead.len()));
        let mut beam = ef.max(k).saturating_add(dead.len()).min(MAX_EF * 2);
        loop {
            let hits = index.search(query, k, beam, |id| !dead.contains(id))?;
            if hits.len() >= want || beam >= index.len() {
                return Ok(hits);
            }
            beam = beam.saturating_mul(2).min(index.len());
        }
    }
}

/// Applies WAL records to an entry. Returns `false` when a full rebuild is required.
fn apply_delta(
    e: &mut Entry,
    recs: &[WalRecord],
    collection: &str,
    embedder: &str,
) -> Result<bool> {
    let Some(index) = e.index.as_mut() else {
        return Ok(false);
    };
    for rec in recs {
        match from_canonical_bytes::<WalPayload>(&rec.payload_bytes)? {
            WalPayload::PutBlock(b) => {
                if b.collection != collection || embedder_of(&b) != embedder {
                    continue;
                }
                if let Some(v) = &b.state_summary.reservoir_embedding {
                    if e.dead.contains(&b.block_id) {
                        return Ok(false);
                    }
                    if v.len() != index.dim() {
                        return Ok(false);
                    }
                    index.insert(b.block_id, v)?;
                }
            }
            WalPayload::DeleteBlock { block_id, .. } | WalPayload::Tombstone { block_id, .. } => {
                if index.contains(&block_id) {
                    e.dead.insert(block_id);
                }
            }
            WalPayload::RevertGlobal { .. } => return Ok(false),
            WalPayload::RevertCollection { collection: c, .. } if c == collection => {
                return Ok(false);
            }
            _ => {}
        }
        e.seq = rec.seq;
    }
    // Rebuild once a quarter of the graph is dead weight.
    Ok(e.dead.len() * 4 <= index.len())
}
