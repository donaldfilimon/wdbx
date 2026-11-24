pub mod ops;

use ops::{Metrics, MetricsLayer, token_interceptor};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::UnixListener;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::UnixListenerStream;
use tonic::{Request, Response, Status, transport::Server};
use wdbx::auth::TokenVerifier;
use wdbx::{
    BlockDraft, BlockId, Db, Metric, PatternInsert, PatternQuery, PatternTableConfig, ProvEdge,
    RetrievalQuery, WriteGateSignals, from_canonical_bytes, to_canonical_bytes,
};
use wdbx_proto::pb::memory_service_server::{MemoryService, MemoryServiceServer};
use wdbx_proto::pb::*;

pub struct WdbxGrpcService {
    db: Arc<Db>,
    metrics: Arc<Metrics>,
    identity: std::sync::OnceLock<Arc<wdbx::replica::ReplicationIdentity>>,
    /// Set to `true` when the server starts shutting down, so long-lived `StreamWal` responses end
    /// and graceful shutdown can finish.
    closing: tokio::sync::watch::Sender<bool>,
}

impl WdbxGrpcService {
    pub fn new(db: Arc<Db>) -> Self {
        Self::with_metrics(db, Arc::new(Metrics::default()))
    }

    pub fn with_metrics(db: Arc<Db>, metrics: Arc<Metrics>) -> Self {
        Self {
            db,
            metrics,
            identity: std::sync::OnceLock::new(),
            closing: tokio::sync::watch::Sender::new(false),
        }
    }
}

impl WdbxGrpcService {
    fn identity(&self) -> Result<Arc<wdbx::replica::ReplicationIdentity>, Status> {
        if let Some(id) = self.identity.get() {
            return Ok(id.clone());
        }
        let id = Arc::new(
            wdbx::replica::ReplicationIdentity::load_or_create(self.db.dir()).map_err(map_err)?,
        );
        Ok(self.identity.get_or_init(|| id).clone())
    }
}

type WalStream =
    std::pin::Pin<Box<dyn tokio_stream::Stream<Item = Result<WalFrameBatch, Status>> + Send>>;

fn wal_bytes(dir: &Path) -> u64 {
    wdbx::wal::list_segments(&dir.join("wal"))
        .map(|segs| {
            segs.iter()
                .filter_map(|(_, p)| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn map_err(e: wdbx::WdbxError) -> Status {
    match e {
        wdbx::WdbxError::NotFound(m) => Status::not_found(m),
        wdbx::WdbxError::InvalidArgument(_) | wdbx::WdbxError::DimensionMismatch { .. } => {
            Status::invalid_argument(e.to_string())
        }
        wdbx::WdbxError::InvalidRewind { .. } => Status::invalid_argument(e.to_string()),
        wdbx::WdbxError::DuplicateTable(t) => {
            Status::already_exists(format!("duplicate_table:{t}"))
        }
        wdbx::WdbxError::DuplicatePattern(t) => {
            Status::already_exists(format!("duplicate_pattern:{t}"))
        }
        wdbx::WdbxError::TableCapacityExceeded { table, capacity } => {
            Status::resource_exhausted(format!("table_capacity:{table}:{capacity}"))
        }
        wdbx::WdbxError::ScopeDenied(m) => Status::permission_denied(m),
        wdbx::WdbxError::ReadOnly(m) => {
            Status::failed_precondition(format!("read-only replica: {m}"))
        }
        _ => Status::internal(e.to_string()),
    }
}

fn mode_from(approx_ef: u32) -> wdbx::SearchMode {
    if approx_ef == 0 {
        wdbx::SearchMode::Exact
    } else {
        wdbx::SearchMode::Approx {
            ef: approx_ef as usize,
        }
    }
}

fn decode_cbor<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Status> {
    from_canonical_bytes(bytes).map_err(|e| Status::invalid_argument(e.to_string()))
}

fn encode_cbor<T: serde::Serialize>(val: &T) -> Result<Vec<u8>, Status> {
    to_canonical_bytes(val).map_err(|e| Status::internal(e.to_string()))
}

fn parse_block_id(bytes: &[u8]) -> Result<BlockId, Status> {
    bytes
        .try_into()
        .map_err(|_| Status::invalid_argument("block_id must be 32 bytes"))
}

#[tonic::async_trait]
impl MemoryService for WdbxGrpcService {
    async fn health(
        &self,
        _request: Request<HealthRequest>,
    ) -> Result<Response<HealthResponse>, Status> {
        let stats = self.db.stats();
        Ok(Response::new(HealthResponse {
            ok: true,
            head_seq: stats.head_seq,
            active_key_id: stats.active_key_id,
            uptime_ms: u64::try_from(self.metrics.uptime().as_millis()).unwrap_or(u64::MAX),
            wal_head_hash: stats.wal_head_hash.to_vec(),
            total_blocks: stats.total_blocks as u64,
        }))
    }

    async fn get_key_registry(
        &self,
        _request: Request<KeyRegistryRequest>,
    ) -> Result<Response<KeyRegistryResponse>, Status> {
        if self.db.is_replica() {
            return Err(Status::failed_precondition(
                "replicas do not serve replication",
            ));
        }
        let reg = self
            .identity()?
            .sign_registry(self.db.key_records())
            .map_err(map_err)?;
        Ok(Response::new(KeyRegistryResponse {
            registry_cbor: encode_cbor(&reg)?,
        }))
    }

    type StreamWalStream = WalStream;

    async fn stream_wal(
        &self,
        request: Request<StreamWalRequest>,
    ) -> Result<Response<Self::StreamWalStream>, Status> {
        if self.db.is_replica() {
            return Err(Status::failed_precondition(
                "replicas do not serve replication",
            ));
        }
        let auth = request.extensions().get::<ops::AuthenticatedKey>().cloned();
        let req = request.into_inner();
        let from = req.from_seq.max(1);
        match self.db.wal_hash_at(from - 1) {
            Some(h) if h.as_slice() == req.expect_prev_hash.as_slice() => {}
            Some(_) => {
                return Err(Status::failed_precondition(format!(
                    "diverged at seq {}",
                    from - 1
                )));
            }
            None => {
                return Err(Status::failed_precondition(format!(
                    "replica is ahead of the leader (asks from seq {from}, leader head {})",
                    self.db.wal_head().0
                )));
            }
        }
        let db = self.db.clone();
        let id = self.identity()?;
        let mut closing = self.closing.subscribe();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            let mut next = from;
            loop {
                if tx.is_closed() || *closing.borrow() {
                    return;
                }
                // The token is checked when the call starts; a revoked key must not keep reading.
                if auth.as_ref().is_some_and(|a| !a.still_authorized()) {
                    let _ = tx
                        .send(Err(Status::unauthenticated("client key was revoked")))
                        .await;
                    return;
                }
                // The WAL head (not the snapshot) so trailing key events are streamed too.
                let (head, _) = db.wal_head();
                if next > head {
                    tokio::select! {
                        _ = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
                        _ = closing.changed() => {}
                    }
                    continue;
                }
                let src = db.clone();
                let frames = match tokio::task::spawn_blocking(move || {
                    src.wal_frames(
                        next,
                        wdbx::replica::MAX_FRAMES_PER_BATCH,
                        wdbx::replica::MAX_BATCH_BYTES,
                    )
                })
                .await
                {
                    Ok(Ok(f)) if !f.is_empty() => f,
                    Ok(Ok(_)) => continue,
                    Ok(Err(e)) => {
                        let _ = tx.send(Err(map_err(e))).await;
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(Status::internal(e.to_string()))).await;
                        return;
                    }
                };
                let last = next + frames.len() as u64 - 1;
                let Some(hash) = db.wal_hash_at(last) else {
                    return;
                };
                let att = id.attest(&frames, last, hash);
                let batch = match encode_cbor(&att) {
                    Ok(a) => WalFrameBatch {
                        frames,
                        attestation_cbor: a,
                    },
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                };
                if tx.send(Ok(batch)).await.is_err() {
                    return;
                }
                next = last + 1;
            }
        });
        Ok(Response::new(Box::pin(
            tokio_stream::wrappers::ReceiverStream::new(rx),
        )))
    }

    async fn metrics(
        &self,
        _request: Request<MetricsRequest>,
    ) -> Result<Response<MetricsResponse>, Status> {
        let snap = self
            .metrics
            .snapshot(self.db.stats().head_seq, wal_bytes(self.db.dir()));
        Ok(Response::new(MetricsResponse {
            metrics_cbor: encode_cbor(&snap)?,
        }))
    }

    async fn put_block(
        &self,
        request: Request<PutBlockRequest>,
    ) -> Result<Response<BlockResponse>, Status> {
        let draft: BlockDraft = decode_cbor(&request.into_inner().draft_cbor)?;
        let blk = self.db.put_block(draft).map_err(map_err)?;
        Ok(Response::new(BlockResponse {
            block_cbor: encode_cbor(&blk)?,
        }))
    }

    async fn put_blocks_batch(
        &self,
        request: Request<PutBlocksBatchRequest>,
    ) -> Result<Response<BlocksResponse>, Status> {
        let drafts: Vec<BlockDraft> = decode_cbor(&request.into_inner().drafts_cbor)?;
        let blocks = self.db.put_blocks_batch(drafts).map_err(map_err)?;
        Ok(Response::new(BlocksResponse {
            blocks_cbor: encode_cbor(&blocks)?,
        }))
    }

    async fn gc_blobs(
        &self,
        request: Request<GcBlobsRequest>,
    ) -> Result<Response<GcBlobsResponse>, Status> {
        let min_age = std::time::Duration::from_millis(request.into_inner().min_age_ms);
        let removed = self.db.gc_blobs(min_age).map_err(map_err)?;
        Ok(Response::new(GcBlobsResponse {
            removed: removed as u64,
        }))
    }

    async fn propose_write(
        &self,
        request: Request<ProposeWriteRequest>,
    ) -> Result<Response<ProposeWriteResponse>, Status> {
        let inner = request.into_inner();
        let draft: BlockDraft = decode_cbor(&inner.draft_cbor)?;
        let signals: WriteGateSignals = decode_cbor(&inner.signals_cbor)?;
        let (decision, blk) = self.db.propose_write(draft, &signals).map_err(map_err)?;
        let block_cbor = match blk {
            Some(b) => Some(encode_cbor(&b)?),
            None => None,
        };
        Ok(Response::new(ProposeWriteResponse {
            decision_cbor: encode_cbor(&decision)?,
            block_cbor,
        }))
    }

    async fn get_block(
        &self,
        request: Request<GetBlockRequest>,
    ) -> Result<Response<GetBlockResponse>, Status> {
        let id = parse_block_id(&request.into_inner().block_id)?;
        let blk = self.db.get(&id);
        let block_cbor = match blk {
            Some(b) => Some(encode_cbor(&b)?),
            None => None,
        };
        Ok(Response::new(GetBlockResponse { block_cbor }))
    }

    async fn delete_block(
        &self,
        request: Request<DeleteBlockRequest>,
    ) -> Result<Response<SeqResponse>, Status> {
        let inner = request.into_inner();
        let id = parse_block_id(&inner.block_id)?;
        let seq = self.db.delete_block(id, inner.reason).map_err(map_err)?;
        Ok(Response::new(SeqResponse { seq }))
    }

    async fn add_edge(
        &self,
        request: Request<AddEdgeRequest>,
    ) -> Result<Response<SeqResponse>, Status> {
        let inner = request.into_inner();
        let id = parse_block_id(&inner.source_block)?;
        let edge: ProvEdge = decode_cbor(&inner.edge_cbor)?;
        let seq = self.db.add_edge(id, edge).map_err(map_err)?;
        Ok(Response::new(SeqResponse { seq }))
    }

    async fn retrieve(
        &self,
        request: Request<RetrieveRequest>,
    ) -> Result<Response<RetrieveResponse>, Status> {
        let inner = request.into_inner();
        let q: RetrievalQuery = decode_cbor(&inner.query_cbor)?;
        let res = self
            .db
            .retrieve_with(&q, mode_from(inner.approx_ef))
            .map_err(map_err)?;
        Ok(Response::new(RetrieveResponse {
            result_cbor: encode_cbor(&res)?,
        }))
    }

    async fn search_vectors(
        &self,
        request: Request<SearchVectorsRequest>,
    ) -> Result<Response<SearchVectorsResponse>, Status> {
        let inner = request.into_inner();
        let metric = if inner.l2_metric {
            Metric::L2
        } else {
            Metric::Cosine
        };
        let hits = self
            .db
            .search_vectors_with(
                &inner.collection,
                &inner.embedder_id,
                &inner.query,
                metric,
                inner.k as usize,
                mode_from(inner.approx_ef),
            )
            .map_err(map_err)?;
        Ok(Response::new(SearchVectorsResponse {
            hits_cbor: encode_cbor(&hits)?,
        }))
    }

    async fn list_collection(
        &self,
        request: Request<ListCollectionRequest>,
    ) -> Result<Response<ListCollectionResponse>, Status> {
        let col = request.into_inner().collection;
        let snap = self.db.snapshot();
        let blocks: Vec<wdbx::WDBXBlock> =
            snap.list_collection(&col).into_iter().cloned().collect();
        Ok(Response::new(ListCollectionResponse {
            blocks_cbor: encode_cbor(&blocks)?,
        }))
    }

    async fn check_anomaly(
        &self,
        request: Request<CheckAnomalyRequest>,
    ) -> Result<Response<CheckAnomalyResponse>, Status> {
        let inner = request.into_inner();
        let rep = self
            .db
            .detect_anomaly(
                &inner.collection,
                &inner.embedder_id,
                &inner.query,
                inner.sample_k as usize,
                inner.k_sigma,
            )
            .map_err(map_err)?;
        Ok(Response::new(CheckAnomalyResponse {
            report_cbor: encode_cbor(&rep)?,
        }))
    }

    async fn rewind_global(
        &self,
        request: Request<RewindGlobalRequest>,
    ) -> Result<Response<SeqResponse>, Status> {
        let inner = request.into_inner();
        let seq = self
            .db
            .rewind_to(inner.target_seq, inner.reason)
            .map_err(map_err)?;
        Ok(Response::new(SeqResponse { seq }))
    }

    async fn rewind_collection(
        &self,
        request: Request<RewindCollectionRequest>,
    ) -> Result<Response<SeqResponse>, Status> {
        let inner = request.into_inner();
        let seq = self
            .db
            .rewind_collection(inner.collection, inner.target_seq, inner.reason)
            .map_err(map_err)?;
        Ok(Response::new(SeqResponse { seq }))
    }

    async fn verify(
        &self,
        request: Request<VerifyRequest>,
    ) -> Result<Response<VerifyResponse>, Status> {
        let inner = request.into_inner();
        let range = match (inner.from_seq, inner.to_seq) {
            (Some(a), Some(b)) => {
                let head = self.db.stats().head_seq;
                if a == 0 || a > b || b > head {
                    return Err(Status::invalid_argument(format!(
                        "verify range {a}..={b} is empty or past the head (seqs run 1..={head})"
                    )));
                }
                Some((a, b))
            }
            (None, None) => None,
            _ => {
                return Err(Status::invalid_argument(
                    "verify needs both from_seq and to_seq, or neither",
                ));
            }
        };
        let rep = self.db.verify(range).map_err(map_err)?;
        Ok(Response::new(VerifyResponse {
            report_cbor: encode_cbor(&rep)?,
        }))
    }

    async fn stats(
        &self,
        _request: Request<StatsRequest>,
    ) -> Result<Response<StatsResponse>, Status> {
        let st = self.db.stats();
        Ok(Response::new(StatsResponse {
            stats_cbor: encode_cbor(&st)?,
        }))
    }

    async fn create_pattern_table(
        &self,
        request: Request<CreatePatternTableRequest>,
    ) -> Result<Response<PatternTableMetaResponse>, Status> {
        let cfg: PatternTableConfig = decode_cbor(&request.into_inner().config_cbor)?;
        let meta = self.db.create_pattern_table(cfg).map_err(map_err)?;
        Ok(Response::new(PatternTableMetaResponse {
            meta_cbor: encode_cbor(&meta)?,
        }))
    }

    async fn insert_pattern(
        &self,
        request: Request<InsertPatternRequest>,
    ) -> Result<Response<PatternEntryResponse>, Status> {
        let inner = request.into_inner();
        let input: PatternInsert = decode_cbor(&inner.insert_cbor)?;
        let entry = self
            .db
            .insert_pattern(&inner.table_name, input)
            .map_err(map_err)?;
        Ok(Response::new(PatternEntryResponse {
            entry_cbor: encode_cbor(&entry)?,
        }))
    }

    async fn query_patterns(
        &self,
        request: Request<QueryPatternsRequest>,
    ) -> Result<Response<QueryPatternsResponse>, Status> {
        let query: PatternQuery = decode_cbor(&request.into_inner().query_cbor)?;
        let result = self.db.query_patterns(&query).map_err(map_err)?;
        Ok(Response::new(QueryPatternsResponse {
            result_cbor: encode_cbor(&result)?,
        }))
    }

    async fn list_pattern_tables(
        &self,
        _request: Request<ListPatternTablesRequest>,
    ) -> Result<Response<ListPatternTablesResponse>, Status> {
        let tables = self.db.list_pattern_tables();
        Ok(Response::new(ListPatternTablesResponse {
            tables_cbor: encode_cbor(&tables)?,
        }))
    }
}

/// Unix-socket listener options.
#[derive(Clone, Default)]
pub struct UdsOptions {
    /// Peer uids allowed to connect. `None` admits only the uid that owns the socket file.
    pub allowed_uids: Option<Vec<u32>>,
    /// Also require per-request tokens on the socket (defence in depth).
    pub verifier: Option<Arc<TokenVerifier>>,
    pub metrics: Option<Arc<Metrics>>,
}

/// TCP listener options. TCP always requires tokens and is restricted to loopback addresses.
#[derive(Clone)]
pub struct TcpOptions {
    pub verifier: Arc<TokenVerifier>,
    pub metrics: Option<Arc<Metrics>>,
}

type ServeResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// The gRPC service as `wdbxd` serves it. Requests may be as large as the responses clients
/// accept; tonic's 4 MiB default is smaller than one `PutBlocksBatch` of a few thousand
/// embedded blocks. Peers are admitted (uid or token) before a request body is read.
fn memory_service(
    db: Arc<Db>,
    metrics: Arc<Metrics>,
) -> (
    MemoryServiceServer<WdbxGrpcService>,
    tokio::sync::watch::Sender<bool>,
) {
    let service = WdbxGrpcService::with_metrics(db, metrics);
    let closing = service.closing.clone();
    let server = MemoryServiceServer::new(service)
        .max_decoding_message_size(wdbx::replica::MAX_MESSAGE_BYTES);
    (server, closing)
}

/// Wraps a server's shutdown future so that, once it fires, open `StreamWal` responses end:
/// tonic's graceful shutdown waits for every in-flight response, and a replica's stream never
/// finishes on its own.
async fn closing_streams(
    closing: tokio::sync::watch::Sender<bool>,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) {
    shutdown.await;
    closing.send_replace(true);
}

/// Serves on a Unix socket, admitting only connections from the socket owner's uid.
pub async fn serve_uds(
    db: Arc<Db>,
    socket_path: PathBuf,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> ServeResult {
    serve_uds_with(db, socket_path, UdsOptions::default(), shutdown).await
}

pub async fn serve_uds_with(
    db: Arc<Db>,
    socket_path: PathBuf,
    opts: UdsOptions,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> ServeResult {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let listener = UnixListener::bind(&socket_path).map_err(|e| {
        format!(
            "cannot bind unix socket {} ({} bytes; most systems cap socket paths near 104): {e}",
            socket_path.display(),
            socket_path.as_os_str().len()
        )
    })?;
    // The peer-uid check below closes the window between bind and chmod.
    std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))?;
    let allowed = opts.allowed_uids.clone().unwrap_or_else(|| {
        vec![
            std::fs::metadata(&socket_path)
                .map(|m| m.uid())
                .unwrap_or(u32::MAX),
        ]
    });
    let metrics = opts.metrics.clone().unwrap_or_default();
    let peer_metrics = metrics.clone();
    let incoming = UnixListenerStream::new(listener).filter_map(move |conn| match conn {
        Ok(stream) => match stream.peer_cred() {
            Ok(cred) if allowed.contains(&cred.uid()) => Some(Ok(stream)),
            _ => {
                peer_metrics.rejected_peer();
                None
            }
        },
        Err(e) => Some(Err(e)),
    });
    let (svc, closing) = memory_service(db, metrics.clone());
    let shutdown = closing_streams(closing, shutdown);
    let mut builder = Server::builder().layer(MetricsLayer(metrics.clone()));
    match opts.verifier {
        Some(v) => {
            builder
                .add_service(tonic::service::interceptor::InterceptedService::new(
                    svc,
                    token_interceptor(v, metrics),
                ))
                .serve_with_incoming_shutdown(incoming, shutdown)
                .await?
        }
        None => {
            builder
                .add_service(svc)
                .serve_with_incoming_shutdown(incoming, shutdown)
                .await?
        }
    }
    let _ = std::fs::remove_file(&socket_path);
    Ok(())
}

/// Serves on loopback TCP. Every request must carry a token from a key in
/// `<data-dir>/authorized_keys.cbor`; the server refuses to start with no authorized keys.
pub async fn serve_tcp(
    db: Arc<Db>,
    addr: SocketAddr,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> ServeResult {
    let verifier = Arc::new(TokenVerifier::open(&db.dir().join("authorized_keys.cbor"))?);
    serve_tcp_with(
        db,
        addr,
        TcpOptions {
            verifier,
            metrics: None,
        },
        shutdown,
    )
    .await
}

pub async fn serve_tcp_with(
    db: Arc<Db>,
    addr: SocketAddr,
    opts: TcpOptions,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> ServeResult {
    if !addr.ip().is_loopback() {
        return Err(format!(
            "refusing to listen on non-loopback {addr}: wdbxd TCP has no TLS; use a loopback address"
        )
        .into());
    }
    if opts.verifier.authorized_count() == 0 {
        return Err(
            "no authorized keys: run `wdbx token keygen` and `wdbx token authorize` first".into(),
        );
    }
    let metrics = opts.metrics.clone().unwrap_or_default();
    let (svc, closing) = memory_service(db, metrics.clone());
    let shutdown = closing_streams(closing, shutdown);
    Server::builder()
        .layer(MetricsLayer(metrics.clone()))
        .add_service(tonic::service::interceptor::InterceptedService::new(
            svc,
            token_interceptor(opts.verifier, metrics),
        ))
        .serve_with_shutdown(addr, shutdown)
        .await?;
    Ok(())
}
