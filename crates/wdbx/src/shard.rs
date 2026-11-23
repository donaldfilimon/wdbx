//! Shared-nothing shard partitions with Copy-on-Write ArcSwap snapshots.

use crate::error::{Result, WdbxError};
use crate::index::{ExactSlabIndex, IndexHit, Metric, VectorIndex};
use crate::pattern::{PatternEntry, PatternTable, PatternTableMeta};
use crate::schema::{BlockId, ProvEdge, WDBXBlock};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use xxhash_rust::xxh3::xxh3_64;

pub const SHARD_BUCKETS: usize = 256;

type ShardBucket = BTreeMap<BlockId, Arc<WDBXBlock>>;

#[derive(Debug, Clone)]
pub struct Shard {
    buckets: [Option<Arc<ShardBucket>>; SHARD_BUCKETS],
    block_count: usize,
    pub index: ExactSlabIndex,
}

impl Default for Shard {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| None),
            block_count: 0,
            index: ExactSlabIndex::default(),
        }
    }
}

impl Shard {
    pub fn get_block(&self, block_id: &BlockId) -> Option<&WDBXBlock> {
        let bucket = block_id[0] as usize;
        self.buckets[bucket]
            .as_ref()
            .and_then(|m| m.get(block_id).map(|a| a.as_ref()))
    }

    pub fn insert_block(&mut self, block: WDBXBlock) -> Result<()> {
        if let Some(vec) = &block.state_summary.reservoir_embedding {
            let embedder = block
                .state_summary
                .embedder_id
                .as_deref()
                .unwrap_or("default");
            self.index
                .insert(&block.collection, embedder, block.block_id, vec)?;
        }
        let id = block.block_id;
        let bucket = id[0] as usize;
        let map =
            Arc::make_mut(self.buckets[bucket].get_or_insert_with(|| Arc::new(BTreeMap::new())));
        if map.insert(id, Arc::new(block)).is_none() {
            self.block_count += 1;
        }
        Ok(())
    }

    pub fn remove_block(&mut self, block_id: &BlockId) -> Option<WDBXBlock> {
        let bucket = block_id[0] as usize;
        let arc_map = self.buckets[bucket].as_mut()?;
        if !arc_map.contains_key(block_id) {
            return None;
        }
        let map = Arc::make_mut(arc_map);
        let removed_arc = map.remove(block_id)?;
        if map.is_empty() {
            self.buckets[bucket] = None;
        }
        self.block_count -= 1;
        let removed = Arc::try_unwrap(removed_arc).unwrap_or_else(|a| (*a).clone());
        let embedder = removed
            .state_summary
            .embedder_id
            .as_deref()
            .unwrap_or("default");
        self.index
            .remove(&removed.collection, embedder, &removed.block_id);
        Some(removed)
    }

    pub fn add_edge(&mut self, source_block: &BlockId, edge: ProvEdge) -> bool {
        let bucket = source_block[0] as usize;
        let Some(arc_map) = self.buckets[bucket].as_mut() else {
            return false;
        };
        if !arc_map.contains_key(source_block) {
            return false;
        }
        let map = Arc::make_mut(arc_map);
        if let Some(blk_arc) = map.get_mut(source_block) {
            Arc::make_mut(blk_arc).provenance.edges.push(edge);
            true
        } else {
            false
        }
    }

    pub fn iter_blocks(&self) -> impl Iterator<Item = &WDBXBlock> {
        self.buckets
            .iter()
            .flatten()
            .flat_map(|b| b.values().map(|a| a.as_ref()))
    }

    pub fn search(
        &self,
        collection: &str,
        embedder_id: &str,
        query: &[f32],
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>> {
        self.index
            .search_slab(collection, embedder_id, query, metric, k)
    }

    pub fn block_count(&self) -> usize {
        self.block_count
    }

    pub fn vector_count(&self) -> usize {
        self.index.total_vectors()
    }
}

#[derive(Debug, Clone)]
pub struct PagedBlockIndex {
    buckets: [Option<Arc<BTreeMap<BlockId, usize>>>; SHARD_BUCKETS],
    len: usize,
}

impl Default for PagedBlockIndex {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| None),
            len: 0,
        }
    }
}

impl PagedBlockIndex {
    pub fn get(&self, id: &BlockId) -> Option<&usize> {
        self.buckets[id[0] as usize]
            .as_ref()
            .and_then(|m| m.get(id))
    }

    pub fn contains_key(&self, id: &BlockId) -> bool {
        self.get(id).is_some()
    }

    pub fn insert(&mut self, id: BlockId, shard_idx: usize) -> Option<usize> {
        let b = id[0] as usize;
        let map = Arc::make_mut(self.buckets[b].get_or_insert_with(|| Arc::new(BTreeMap::new())));
        let prev = map.insert(id, shard_idx);
        if prev.is_none() {
            self.len += 1;
        }
        prev
    }

    pub fn remove(&mut self, id: &BlockId) -> Option<usize> {
        let b = id[0] as usize;
        let arc_map = self.buckets[b].as_mut()?;
        if !arc_map.contains_key(id) {
            return None;
        }
        let map = Arc::make_mut(arc_map);
        let prev = map.remove(id);
        if prev.is_some() {
            self.len -= 1;
        }
        if map.is_empty() {
            self.buckets[b] = None;
        }
        prev
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BlockId, &usize)> {
        self.buckets.iter().flatten().flat_map(|m| m.iter())
    }
}

#[derive(Debug, Clone)]
pub struct CollectionSet {
    buckets: [Option<Arc<BTreeSet<BlockId>>>; SHARD_BUCKETS],
    len: usize,
}

impl Default for CollectionSet {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| None),
            len: 0,
        }
    }
}

impl CollectionSet {
    pub fn insert(&mut self, id: BlockId) -> bool {
        let b = id[0] as usize;
        let set = Arc::make_mut(self.buckets[b].get_or_insert_with(|| Arc::new(BTreeSet::new())));
        if set.insert(id) {
            self.len += 1;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, id: &BlockId) -> bool {
        let b = id[0] as usize;
        let Some(arc_set) = self.buckets[b].as_mut() else {
            return false;
        };
        if !arc_set.contains(id) {
            return false;
        }
        let set = Arc::make_mut(arc_set);
        let removed = set.remove(id);
        if removed {
            self.len -= 1;
        }
        if set.is_empty() {
            self.buckets[b] = None;
        }
        removed
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &BlockId> {
        self.buckets.iter().flatten().flat_map(|s| s.iter())
    }
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub seq: u64,
    pub wal_head_hash: [u8; 32],
    pub shards: Vec<Arc<Shard>>,
    pub block_index: PagedBlockIndex, // block_id -> shard_idx
    pub collection_blocks: BTreeMap<String, Arc<CollectionSet>>,
    pub edge_sources: CollectionSet,
    pub pattern_tables: BTreeMap<String, Arc<PatternTable>>,
}

impl Snapshot {
    pub fn empty(num_shards: usize) -> Self {
        let n = num_shards.max(1);
        let shards = (0..n).map(|_| Arc::new(Shard::default())).collect();
        Self {
            seq: 0,
            wal_head_hash: [0u8; 32],
            shards,
            block_index: PagedBlockIndex::default(),
            collection_blocks: BTreeMap::new(),
            edge_sources: CollectionSet::default(),
            pattern_tables: BTreeMap::new(),
        }
    }

    pub fn version(&self) -> u64 {
        self.seq
    }

    pub fn num_shards(&self) -> usize {
        self.shards.len()
    }

    pub fn shard_for(&self, collection: &str, block_id: &BlockId) -> usize {
        let mut buf = Vec::with_capacity(collection.len() + 32);
        buf.extend_from_slice(collection.as_bytes());
        buf.extend_from_slice(block_id);
        (xxh3_64(&buf) as usize) % self.shards.len()
    }

    pub fn get(&self, block_id: &BlockId) -> Option<&WDBXBlock> {
        let &shard_idx = self.block_index.get(block_id)?;
        self.shards[shard_idx].get_block(block_id)
    }

    pub fn list_collection(&self, collection: &str) -> Vec<&WDBXBlock> {
        let Some(ids) = self.collection_blocks.get(collection) else {
            return Vec::new();
        };
        ids.iter().filter_map(|id| self.get(id)).collect()
    }

    pub fn iter_edge_sources(&self) -> impl Iterator<Item = &WDBXBlock> {
        self.edge_sources.iter().filter_map(|id| self.get(id))
    }

    pub fn collection_ids(&self, collection: &str) -> Vec<BlockId> {
        let Some(ids) = self.collection_blocks.get(collection) else {
            return Vec::new();
        };
        ids.iter().copied().collect()
    }

    pub fn collection_counts(&self) -> BTreeMap<String, usize> {
        self.collection_blocks
            .iter()
            .map(|(k, v)| (k.clone(), v.len()))
            .collect()
    }

    pub fn total_blocks(&self) -> usize {
        self.block_index.len()
    }

    pub fn total_vectors(&self) -> usize {
        self.shards.iter().map(|s| s.vector_count()).sum()
    }

    /// Deterministic root hash over materialized block IDs, collections, and pattern tables.
    pub fn index_root_hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.seq.to_le_bytes());
        for (id, shard_idx) in self.block_index.iter() {
            hasher.update(id);
            hasher.update((*shard_idx as u64).to_le_bytes());
        }
        if !self.pattern_tables.is_empty() {
            hasher.update(b"pattern_tables");
            hasher.update((self.pattern_tables.len() as u64).to_le_bytes());
            for (name, table) in &self.pattern_tables {
                hasher.update((name.len() as u64).to_le_bytes());
                hasher.update(name.as_bytes());
                hasher.update((table.entries.len() as u64).to_le_bytes());
                for entry in &table.entries {
                    hasher.update(entry.entry_id);
                }
            }
        }
        hasher.finalize().into()
    }

    pub fn apply_create_pattern_table(&mut self, meta: PatternTableMeta) -> Result<()> {
        let name = meta.config.name.clone();
        if self.pattern_tables.contains_key(&name) {
            return Err(WdbxError::DuplicateTable(name));
        }
        self.pattern_tables
            .insert(name, Arc::new(PatternTable::new(meta)));
        Ok(())
    }

    pub fn apply_insert_pattern(&mut self, table_name: &str, entry: PatternEntry) -> Result<()> {
        let table_arc = self
            .pattern_tables
            .get_mut(table_name)
            .ok_or_else(|| WdbxError::NotFound(format!("pattern table {table_name}")))?;
        Arc::make_mut(table_arc).insert_entry(entry)
    }

    pub fn restore_pattern_table(&mut self, table: PatternTable) {
        self.pattern_tables
            .insert(table.meta.config.name.clone(), Arc::new(table));
    }

    pub fn apply_put(&mut self, block: WDBXBlock) -> Result<()> {
        let shard_idx = self.shard_for(&block.collection, &block.block_id);
        let id = block.block_id;
        let coll = block.collection.clone();
        let has_edges = !block.provenance.edges.is_empty();
        let old_idx = self.block_index.get(&id).copied();
        if let Some(old) = old_idx
            && old != shard_idx
        {
            Arc::make_mut(&mut self.shards[old]).remove_block(&id);
        }
        Arc::make_mut(&mut self.shards[shard_idx]).insert_block(block)?;
        if old_idx.is_none() {
            let set = self
                .collection_blocks
                .entry(coll)
                .or_insert_with(|| Arc::new(CollectionSet::default()));
            Arc::make_mut(set).insert(id);
        }
        if has_edges {
            self.edge_sources.insert(id);
        } else if old_idx.is_some() {
            self.edge_sources.remove(&id);
        }
        self.block_index.insert(id, shard_idx);
        Ok(())
    }

    pub fn apply_delete(&mut self, block_id: &BlockId) -> Option<WDBXBlock> {
        let shard_idx = self.block_index.remove(block_id)?;
        let removed = Arc::make_mut(&mut self.shards[shard_idx]).remove_block(block_id)?;
        self.edge_sources.remove(block_id);
        if let Some(set_arc) = self.collection_blocks.get_mut(&removed.collection) {
            let set = Arc::make_mut(set_arc);
            set.remove(block_id);
            if set.is_empty() {
                self.collection_blocks.remove(&removed.collection);
            }
        }
        Some(removed)
    }

    pub fn apply_edge(&mut self, source_block: &BlockId, edge: ProvEdge) -> bool {
        let Some(&shard_idx) = self.block_index.get(source_block) else {
            return false;
        };
        let added = Arc::make_mut(&mut self.shards[shard_idx]).add_edge(source_block, edge);
        if added {
            self.edge_sources.insert(*source_block);
        }
        added
    }
}
