//! Server-side operations: request metrics (a tower layer), token authentication (a tonic
//! interceptor) and Unix-socket peer-credential filtering.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tonic::codegen::http;
use tonic::{Request, Status};
use wdbx::auth::{AUTH_METADATA_KEY, TokenVerifier};
use wdbx::ops::{LATENCY_BUCKETS_US, MethodMetrics, MetricsSnapshot};

/// Metrics key for requests whose path is not a known method.
pub const OTHER_PATH: &str = "other";
const SERVICE_PREFIX: &str = "/wdbx.v1.MemoryService/";
const KNOWN_METHODS: &[&str] = &[
    "Health",
    "Metrics",
    "PutBlock",
    "PutBlocksBatch",
    "GcBlobs",
    "ProposeWrite",
    "GetBlock",
    "DeleteBlock",
    "AddEdge",
    "Retrieve",
    "SearchVectors",
    "ListCollection",
    "CheckAnomaly",
    "RewindGlobal",
    "RewindCollection",
    "Verify",
    "Stats",
    "CreatePatternTable",
    "InsertPattern",
    "QueryPatterns",
    "ListPatternTables",
];

fn is_known_method(path: &str) -> bool {
    path.strip_prefix(SERVICE_PREFIX)
        .is_some_and(|m| KNOWN_METHODS.contains(&m))
}

/// Process-wide request counters shared by every listener of one `wdbxd`.
pub struct Metrics {
    started: Instant,
    methods: Mutex<BTreeMap<String, MethodMetrics>>,
    rejected_peers: AtomicU64,
    auth_failures: AtomicU64,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            methods: Mutex::new(BTreeMap::new()),
            rejected_peers: AtomicU64::new(0),
            auth_failures: AtomicU64::new(0),
        }
    }
}

impl Metrics {
    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn record(&self, path: &str, elapsed: Duration, error: bool) {
        // Only real methods get their own entry; client-chosen paths can't grow the map.
        let path = if is_known_method(path) {
            path
        } else {
            OTHER_PATH
        };
        let us = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        let bucket = LATENCY_BUCKETS_US
            .iter()
            .position(|b| us <= *b)
            .unwrap_or(LATENCY_BUCKETS_US.len());
        let mut m = self.methods.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry(path.to_owned()).or_insert_with(|| MethodMetrics {
            latency_buckets: vec![0; LATENCY_BUCKETS_US.len() + 1],
            ..MethodMetrics::default()
        });
        e.requests += 1;
        e.errors += u64::from(error);
        e.latency_buckets[bucket] += 1;
        e.total_latency_us = e.total_latency_us.saturating_add(us);
    }

    pub fn rejected_peer(&self) {
        self.rejected_peers.fetch_add(1, Ordering::Relaxed);
    }

    pub fn auth_failure(&self) {
        self.auth_failures.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self, head_seq: u64, wal_bytes: u64) -> MetricsSnapshot {
        MetricsSnapshot {
            uptime_ms: u64::try_from(self.uptime().as_millis()).unwrap_or(u64::MAX),
            head_seq,
            wal_bytes,
            rejected_peers: self.rejected_peers.load(Ordering::Relaxed),
            auth_failures: self.auth_failures.load(Ordering::Relaxed),
            methods: self
                .methods
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
}

/// Tower layer recording per-method request count, gRPC error count and latency.
#[derive(Clone)]
pub struct MetricsLayer(pub Arc<Metrics>);

impl<S> tower::Layer<S> for MetricsLayer {
    type Service = MetricsService<S>;
    fn layer(&self, inner: S) -> Self::Service {
        MetricsService {
            inner,
            metrics: self.0.clone(),
        }
    }
}

#[derive(Clone)]
pub struct MetricsService<S> {
    inner: S,
    metrics: Arc<Metrics>,
}

impl<S, B, RB> tower::Service<http::Request<B>> for MetricsService<S>
where
    S: tower::Service<http::Request<B>, Response = http::Response<RB>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    RB: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: http::Request<B>) -> Self::Future {
        let path = req.uri().path().to_owned();
        let metrics = self.metrics.clone();
        let start = Instant::now();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await;
            // Unary errors are "trailers-only" responses: grpc-status sits in the headers.
            let error = match &res {
                Ok(resp) => resp
                    .headers()
                    .get("grpc-status")
                    .is_some_and(|v| v.as_bytes() != b"0"),
                Err(_) => true,
            };
            metrics.record(&path, start.elapsed(), error);
            res
        })
    }
}

/// The key that authenticated a request, attached by [`token_interceptor`] so a long-lived
/// response (`StreamWal`) can notice the key being revoked after the call started.
#[derive(Clone)]
pub struct AuthenticatedKey {
    verifier: Arc<TokenVerifier>,
    key_id: String,
}

impl AuthenticatedKey {
    pub fn still_authorized(&self) -> bool {
        self.verifier.is_authorized(&self.key_id)
    }
}

/// Builds the tonic interceptor that requires a valid per-request token.
pub fn token_interceptor(
    verifier: Arc<TokenVerifier>,
    metrics: Arc<Metrics>,
) -> impl FnMut(Request<()>) -> Result<Request<()>, Status> + Clone {
    move |req: Request<()>| {
        let token = req
            .metadata()
            .get(AUTH_METADATA_KEY)
            .and_then(|v| v.to_str().ok());
        match verifier.verify(token, wdbx::current_unix_ms()) {
            Ok(key_id) => {
                let mut req = req;
                req.extensions_mut().insert(AuthenticatedKey {
                    verifier: verifier.clone(),
                    key_id,
                });
                Ok(req)
            }
            Err(e) => {
                metrics.auth_failure();
                Err(Status::unauthenticated(e.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_paths_share_one_metrics_entry() {
        let m = Metrics::default();
        for i in 0..1000 {
            m.record(&format!("/x{i}"), Duration::from_micros(5), true);
        }
        m.record(
            "/wdbx.v1.MemoryService/PutBlock",
            Duration::from_micros(5),
            false,
        );
        m.record(
            "/wdbx.v1.MemoryService/NotAMethod",
            Duration::from_micros(5),
            true,
        );
        let snap = m.snapshot(0, 0);
        assert_eq!(snap.methods.len(), 2);
        assert_eq!(snap.methods[OTHER_PATH].requests, 1001);
        assert_eq!(snap.methods["/wdbx.v1.MemoryService/PutBlock"].requests, 1);
    }
}
