//! Unified async storage trait implemented by both embedded `Db` and remote `wdbxd` client.

use crate::anomaly::AnomalyReport;
use crate::approx::SearchMode;
use crate::error::Result;
use crate::index::{IndexHit, Metric};
use crate::mvcc::{Db, DbStats, VerifyReport};
use crate::pattern::{
    PatternEntry, PatternInsert, PatternQuery, PatternQueryResult, PatternTableConfig,
    PatternTableMeta,
};
use crate::retrieval::{RetrievalQuery, RetrievalResult};
use crate::schema::{BlockDraft, BlockId, ProvEdge, WDBXBlock};
use crate::write_gate::{WriteGateDecision, WriteGateSignals};
use async_trait::async_trait;
use std::sync::Arc;

#[async_trait]
pub trait WdbxStore: Send + Sync {
    async fn put_block(&self, draft: BlockDraft) -> Result<WDBXBlock>;
    /// Writes all drafts atomically (all or none). The default falls back to sequential
    /// `put_block` calls, which is not atomic; both built-in stores override it.
    async fn put_blocks_batch(&self, drafts: Vec<BlockDraft>) -> Result<Vec<WDBXBlock>> {
        let mut out = Vec::with_capacity(drafts.len());
        for d in drafts {
            out.push(self.put_block(d).await?);
        }
        Ok(out)
    }
    /// Collects unreferenced blobs older than `min_age`. Unsupported by default.
    async fn gc_blobs(&self, min_age: std::time::Duration) -> Result<usize> {
        let _ = min_age;
        Err(crate::error::WdbxError::InvalidArgument(
            "gc_blobs is not supported by this store".into(),
        ))
    }
    async fn propose_write(
        &self,
        draft: BlockDraft,
        signals: WriteGateSignals,
    ) -> Result<(WriteGateDecision, Option<WDBXBlock>)>;
    async fn get_block(&self, block_id: BlockId) -> Result<Option<WDBXBlock>>;
    async fn delete_block(&self, block_id: BlockId, reason: String) -> Result<u64>;
    async fn add_edge(&self, source_block: BlockId, edge: ProvEdge) -> Result<u64>;
    async fn retrieve(&self, query: RetrievalQuery) -> Result<RetrievalResult>;
    async fn search_vectors(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>>;
    /// Vector search with an explicit [`SearchMode`]. The default supports only `Exact`.
    async fn search_vectors_with(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
        mode: SearchMode,
    ) -> Result<Vec<IndexHit>> {
        match mode {
            SearchMode::Exact => {
                self.search_vectors(collection, embedder_id, query, metric, k)
                    .await
            }
            SearchMode::Approx { .. } => Err(crate::error::WdbxError::InvalidArgument(
                "approximate search is not supported by this store".into(),
            )),
        }
    }
    /// Retrieval with an explicit [`SearchMode`]. The default supports only `Exact`.
    async fn retrieve_with(
        &self,
        query: RetrievalQuery,
        mode: SearchMode,
    ) -> Result<RetrievalResult> {
        match mode {
            SearchMode::Exact => self.retrieve(query).await,
            SearchMode::Approx { .. } => Err(crate::error::WdbxError::InvalidArgument(
                "approximate retrieval is not supported by this store".into(),
            )),
        }
    }
    async fn list_collection(&self, collection: String) -> Result<Vec<WDBXBlock>>;
    async fn check_anomaly(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        sample_k: usize,
        k_sigma: f32,
    ) -> Result<AnomalyReport>;
    async fn rewind_global(&self, target_seq: u64, reason: String) -> Result<u64>;
    async fn rewind_collection(
        &self,
        collection: String,
        target_seq: u64,
        reason: String,
    ) -> Result<u64>;
    async fn verify(&self, range: Option<(u64, u64)>) -> Result<VerifyReport>;
    async fn stats(&self) -> Result<DbStats>;
    async fn create_pattern_table(&self, config: PatternTableConfig) -> Result<PatternTableMeta>;
    async fn insert_pattern(
        &self,
        table_name: String,
        input: PatternInsert,
    ) -> Result<PatternEntry>;
    async fn query_patterns(&self, query: PatternQuery) -> Result<PatternQueryResult>;
    async fn list_pattern_tables(&self) -> Result<Vec<PatternTableMeta>>;
}

pub struct EmbeddedStore {
    db: Arc<Db>,
}

impl EmbeddedStore {
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub fn db(&self) -> &Arc<Db> {
        &self.db
    }
}

#[async_trait]
impl WdbxStore for EmbeddedStore {
    async fn put_block(&self, draft: BlockDraft) -> Result<WDBXBlock> {
        self.db.put_block(draft)
    }

    async fn put_blocks_batch(&self, drafts: Vec<BlockDraft>) -> Result<Vec<WDBXBlock>> {
        self.db.put_blocks_batch(drafts)
    }

    async fn gc_blobs(&self, min_age: std::time::Duration) -> Result<usize> {
        self.db.gc_blobs(min_age)
    }

    async fn propose_write(
        &self,
        draft: BlockDraft,
        signals: WriteGateSignals,
    ) -> Result<(WriteGateDecision, Option<WDBXBlock>)> {
        self.db.propose_write(draft, &signals)
    }

    async fn get_block(&self, block_id: BlockId) -> Result<Option<WDBXBlock>> {
        Ok(self.db.get(&block_id))
    }

    async fn delete_block(&self, block_id: BlockId, reason: String) -> Result<u64> {
        self.db.delete_block(block_id, reason)
    }

    async fn add_edge(&self, source_block: BlockId, edge: ProvEdge) -> Result<u64> {
        self.db.add_edge(source_block, edge)
    }

    async fn retrieve(&self, query: RetrievalQuery) -> Result<RetrievalResult> {
        self.db.retrieve(&query)
    }

    async fn search_vectors(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>> {
        self.db
            .search_vectors(&collection, &embedder_id, &query, metric, k)
    }

    async fn search_vectors_with(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
        mode: SearchMode,
    ) -> Result<Vec<IndexHit>> {
        self.db
            .search_vectors_with(&collection, &embedder_id, &query, metric, k, mode)
    }

    async fn retrieve_with(
        &self,
        query: RetrievalQuery,
        mode: SearchMode,
    ) -> Result<RetrievalResult> {
        self.db.retrieve_with(&query, mode)
    }

    async fn list_collection(&self, collection: String) -> Result<Vec<WDBXBlock>> {
        Ok(self
            .db
            .snapshot()
            .list_collection(&collection)
            .into_iter()
            .cloned()
            .collect())
    }

    async fn check_anomaly(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        sample_k: usize,
        k_sigma: f32,
    ) -> Result<AnomalyReport> {
        self.db
            .detect_anomaly(&collection, &embedder_id, &query, sample_k, k_sigma)
    }

    async fn rewind_global(&self, target_seq: u64, reason: String) -> Result<u64> {
        self.db.rewind_to(target_seq, reason)
    }

    async fn rewind_collection(
        &self,
        collection: String,
        target_seq: u64,
        reason: String,
    ) -> Result<u64> {
        self.db.rewind_collection(collection, target_seq, reason)
    }

    async fn verify(&self, range: Option<(u64, u64)>) -> Result<VerifyReport> {
        self.db.verify(range)
    }

    async fn stats(&self) -> Result<DbStats> {
        Ok(self.db.stats())
    }

    async fn create_pattern_table(&self, config: PatternTableConfig) -> Result<PatternTableMeta> {
        self.db.create_pattern_table(config)
    }

    async fn insert_pattern(
        &self,
        table_name: String,
        input: PatternInsert,
    ) -> Result<PatternEntry> {
        self.db.insert_pattern(&table_name, input)
    }

    async fn query_patterns(&self, query: PatternQuery) -> Result<PatternQueryResult> {
        self.db.query_patterns(&query)
    }

    async fn list_pattern_tables(&self) -> Result<Vec<PatternTableMeta>> {
        Ok(self.db.list_pattern_tables())
    }
}
