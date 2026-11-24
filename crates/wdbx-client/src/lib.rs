use async_trait::async_trait;
use hyper_util::rt::TokioIo;
use std::path::Path;
use tokio::net::UnixStream;
use tonic::transport::{Channel, Endpoint, Uri};
use tower::service_fn;
use wdbx::{
    AnomalyReport, BlockDraft, BlockId, DbStats, IndexHit, Metric, PatternEntry, PatternInsert,
    PatternQuery, PatternQueryResult, PatternTableConfig, PatternTableMeta, ProvEdge, Result,
    RetrievalQuery, RetrievalResult, VerifyReport, WDBXBlock, WdbxError, WdbxStore,
    WriteGateDecision, WriteGateSignals, from_canonical_bytes, to_canonical_bytes,
};
use wdbx_proto::pb::memory_service_client::MemoryServiceClient;
use wdbx_proto::pb::*;

#[derive(Clone)]
pub struct WdbxClient {
    inner: MemoryServiceClient<Channel>,
}

impl WdbxClient {
    pub async fn connect_tcp(addr: &str) -> Result<Self> {
        let ep = Endpoint::from_shared(addr.to_owned())
            .map_err(|e| WdbxError::InvalidArgument(e.to_string()))?;
        let ch = ep
            .connect()
            .await
            .map_err(|e| WdbxError::Io(std::io::Error::other(e.to_string())))?;
        Ok(Self {
            inner: MemoryServiceClient::new(ch),
        })
    }

    pub async fn connect_uds(socket_path: impl AsRef<Path>) -> Result<Self> {
        let path = socket_path.as_ref().to_path_buf();
        let ch = Endpoint::try_from("http://[::]:50051")
            .map_err(|e| WdbxError::InvalidArgument(e.to_string()))?
            .connect_with_connector(service_fn(move |_: Uri| {
                let p = path.clone();
                async move {
                    let stream = UnixStream::connect(p).await?;
                    Ok::<_, std::io::Error>(TokioIo::new(stream))
                }
            }))
            .await
            .map_err(|e| WdbxError::Io(std::io::Error::other(e.to_string())))?;
        Ok(Self {
            inner: MemoryServiceClient::new(ch),
        })
    }

    pub async fn health(&self) -> Result<(bool, u64, String)> {
        let mut cli = self.inner.clone();
        let resp = cli
            .health(HealthRequest {})
            .await
            .map_err(map_status)?
            .into_inner();
        Ok((resp.ok, resp.head_seq, resp.active_key_id))
    }
}

fn map_status(s: tonic::Status) -> WdbxError {
    let msg = s.message();
    match s.code() {
        tonic::Code::NotFound => WdbxError::NotFound(msg.to_owned()),
        tonic::Code::InvalidArgument => WdbxError::InvalidArgument(msg.to_owned()),
        tonic::Code::AlreadyExists => {
            if let Some(t) = msg.strip_prefix("duplicate_table:") {
                WdbxError::DuplicateTable(t.to_owned())
            } else if let Some(t) = msg.strip_prefix("duplicate_pattern:") {
                WdbxError::DuplicatePattern(t.to_owned())
            } else {
                WdbxError::DuplicatePattern(msg.to_owned())
            }
        }
        tonic::Code::ResourceExhausted => {
            if let Some((table, cap_str)) = msg.rsplit_once(':')
                && let Ok(capacity) = cap_str.parse::<usize>()
            {
                WdbxError::TableCapacityExceeded {
                    table: table.to_owned(),
                    capacity,
                }
            } else {
                WdbxError::TableCapacityExceeded {
                    table: msg.to_owned(),
                    capacity: 0,
                }
            }
        }
        tonic::Code::PermissionDenied => WdbxError::ScopeDenied(msg.to_owned()),
        _ => WdbxError::Io(std::io::Error::other(format!("gRPC {}: {}", s.code(), msg))),
    }
}

#[async_trait]
impl WdbxStore for WdbxClient {
    async fn put_block(&self, draft: BlockDraft) -> Result<WDBXBlock> {
        let mut cli = self.inner.clone();
        let req = PutBlockRequest {
            draft_cbor: to_canonical_bytes(&draft)?,
        };
        let resp = cli.put_block(req).await.map_err(map_status)?.into_inner();
        from_canonical_bytes(&resp.block_cbor)
    }

    async fn put_blocks_batch(&self, drafts: Vec<BlockDraft>) -> Result<Vec<WDBXBlock>> {
        let mut cli = self.inner.clone();
        let req = PutBlocksBatchRequest {
            drafts_cbor: to_canonical_bytes(&drafts)?,
        };
        let resp = cli
            .put_blocks_batch(req)
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.blocks_cbor)
    }

    async fn gc_blobs(&self, min_age: std::time::Duration) -> Result<usize> {
        let mut cli = self.inner.clone();
        let req = GcBlobsRequest {
            min_age_ms: u64::try_from(min_age.as_millis()).unwrap_or(u64::MAX),
        };
        let resp = cli.gc_blobs(req).await.map_err(map_status)?.into_inner();
        Ok(resp.removed as usize)
    }

    async fn propose_write(
        &self,
        draft: BlockDraft,
        signals: WriteGateSignals,
    ) -> Result<(WriteGateDecision, Option<WDBXBlock>)> {
        let mut cli = self.inner.clone();
        let req = ProposeWriteRequest {
            draft_cbor: to_canonical_bytes(&draft)?,
            signals_cbor: to_canonical_bytes(&signals)?,
        };
        let resp = cli
            .propose_write(req)
            .await
            .map_err(map_status)?
            .into_inner();
        let decision = from_canonical_bytes(&resp.decision_cbor)?;
        let blk = match resp.block_cbor {
            Some(bytes) => Some(from_canonical_bytes(&bytes)?),
            None => None,
        };
        Ok((decision, blk))
    }

    async fn get_block(&self, block_id: BlockId) -> Result<Option<WDBXBlock>> {
        let mut cli = self.inner.clone();
        let resp = cli
            .get_block(GetBlockRequest {
                block_id: block_id.to_vec(),
            })
            .await
            .map_err(map_status)?
            .into_inner();
        match resp.block_cbor {
            Some(bytes) => Ok(Some(from_canonical_bytes(&bytes)?)),
            None => Ok(None),
        }
    }

    async fn delete_block(&self, block_id: BlockId, reason: String) -> Result<u64> {
        let mut cli = self.inner.clone();
        let resp = cli
            .delete_block(DeleteBlockRequest {
                block_id: block_id.to_vec(),
                reason,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        Ok(resp.seq)
    }

    async fn add_edge(&self, source_block: BlockId, edge: ProvEdge) -> Result<u64> {
        let mut cli = self.inner.clone();
        let resp = cli
            .add_edge(AddEdgeRequest {
                source_block: source_block.to_vec(),
                edge_cbor: to_canonical_bytes(&edge)?,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        Ok(resp.seq)
    }

    async fn retrieve(&self, query: RetrievalQuery) -> Result<RetrievalResult> {
        let mut cli = self.inner.clone();
        let resp = cli
            .retrieve(RetrieveRequest {
                query_cbor: to_canonical_bytes(&query)?,
                approx_ef: 0,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.result_cbor)
    }

    async fn search_vectors(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
    ) -> Result<Vec<IndexHit>> {
        let mut cli = self.inner.clone();
        let resp = cli
            .search_vectors(SearchVectorsRequest {
                collection,
                embedder_id,
                query,
                l2_metric: metric == Metric::L2,
                k: k as u32,
                approx_ef: 0,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.hits_cbor)
    }

    async fn search_vectors_with(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        metric: Metric,
        k: usize,
        mode: wdbx::SearchMode,
    ) -> Result<Vec<IndexHit>> {
        let mut cli = self.inner.clone();
        let resp = cli
            .search_vectors(SearchVectorsRequest {
                collection,
                embedder_id,
                query,
                l2_metric: metric == Metric::L2,
                k: k as u32,
                approx_ef: approx_ef(mode),
            })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.hits_cbor)
    }

    async fn retrieve_with(
        &self,
        query: RetrievalQuery,
        mode: wdbx::SearchMode,
    ) -> Result<RetrievalResult> {
        let mut cli = self.inner.clone();
        let resp = cli
            .retrieve(RetrieveRequest {
                query_cbor: to_canonical_bytes(&query)?,
                approx_ef: approx_ef(mode),
            })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.result_cbor)
    }

    async fn list_collection(&self, collection: String) -> Result<Vec<WDBXBlock>> {
        let mut cli = self.inner.clone();
        let resp = cli
            .list_collection(ListCollectionRequest { collection })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.blocks_cbor)
    }

    async fn check_anomaly(
        &self,
        collection: String,
        embedder_id: String,
        query: Vec<f32>,
        sample_k: usize,
        k_sigma: f32,
    ) -> Result<AnomalyReport> {
        let mut cli = self.inner.clone();
        let resp = cli
            .check_anomaly(CheckAnomalyRequest {
                collection,
                embedder_id,
                query,
                sample_k: sample_k as u32,
                k_sigma,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.report_cbor)
    }

    async fn rewind_global(&self, target_seq: u64, reason: String) -> Result<u64> {
        let mut cli = self.inner.clone();
        let resp = cli
            .rewind_global(RewindGlobalRequest { target_seq, reason })
            .await
            .map_err(map_status)?
            .into_inner();
        Ok(resp.seq)
    }

    async fn rewind_collection(
        &self,
        collection: String,
        target_seq: u64,
        reason: String,
    ) -> Result<u64> {
        let mut cli = self.inner.clone();
        let resp = cli
            .rewind_collection(RewindCollectionRequest {
                collection,
                target_seq,
                reason,
            })
            .await
            .map_err(map_status)?
            .into_inner();
        Ok(resp.seq)
    }

    async fn verify(&self, range: Option<(u64, u64)>) -> Result<VerifyReport> {
        let mut cli = self.inner.clone();
        let (from_seq, to_seq) = match range {
            Some((a, b)) => (Some(a), Some(b)),
            None => (None, None),
        };
        let resp = cli
            .verify(VerifyRequest { from_seq, to_seq })
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.report_cbor)
    }

    async fn stats(&self) -> Result<DbStats> {
        let mut cli = self.inner.clone();
        let resp = cli
            .stats(StatsRequest {})
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.stats_cbor)
    }

    async fn create_pattern_table(&self, config: PatternTableConfig) -> Result<PatternTableMeta> {
        let mut cli = self.inner.clone();
        let req = CreatePatternTableRequest {
            config_cbor: to_canonical_bytes(&config)?,
        };
        let resp = cli
            .create_pattern_table(req)
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.meta_cbor)
    }

    async fn insert_pattern(
        &self,
        table_name: String,
        input: PatternInsert,
    ) -> Result<PatternEntry> {
        let mut cli = self.inner.clone();
        let req = InsertPatternRequest {
            table_name,
            insert_cbor: to_canonical_bytes(&input)?,
        };
        let resp = cli
            .insert_pattern(req)
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.entry_cbor)
    }

    async fn query_patterns(&self, query: PatternQuery) -> Result<PatternQueryResult> {
        let mut cli = self.inner.clone();
        let req = QueryPatternsRequest {
            query_cbor: to_canonical_bytes(&query)?,
        };
        let resp = cli
            .query_patterns(req)
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.result_cbor)
    }

    async fn list_pattern_tables(&self) -> Result<Vec<PatternTableMeta>> {
        let mut cli = self.inner.clone();
        let resp = cli
            .list_pattern_tables(ListPatternTablesRequest {})
            .await
            .map_err(map_status)?
            .into_inner();
        from_canonical_bytes(&resp.tables_cbor)
    }
}

fn approx_ef(mode: wdbx::SearchMode) -> u32 {
    match mode {
        wdbx::SearchMode::Exact => 0,
        wdbx::SearchMode::Approx { ef } => u32::try_from(ef.max(1)).unwrap_or(u32::MAX),
    }
}
