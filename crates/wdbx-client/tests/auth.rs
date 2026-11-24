//! W4: wdbxd authentication and operations, end to end over real sockets.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use wdbx::auth::{AuthorizedKeys, ClientKey, TokenVerifier};
use wdbx::{BlockDraft, Db, DbOptions, WdbxError, WdbxStore, current_unix_ms};
use wdbx_client::WdbxClient;
use wdbx_server::ops::Metrics;
use wdbx_server::{TcpOptions, UdsOptions};

fn free_loopback_addr() -> SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

fn authorize(path: &Path, key: &ClientKey) {
    let mut ak = AuthorizedKeys::load(path).unwrap();
    ak.authorize(key.public_key(), "test");
    ak.save(path).unwrap();
}

fn key_copy(dir: &Path, key: &ClientKey, name: &str) -> ClientKey {
    let p = dir.join(name);
    key.save(&p).unwrap();
    ClientKey::load(&p).unwrap()
}

async fn wait_for_socket(p: &Path) {
    for _ in 0..100 {
        if p.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("socket {} never appeared", p.display());
}

/// Retries until the server is listening; the key is reloaded from `key_path` on each attempt
/// because a connection attempt consumes it.
async fn connect_tcp_retry(addr: SocketAddr, key_path: Option<&Path>) -> WdbxClient {
    let url = format!("http://{addr}");
    for _ in 0..100 {
        let res = match key_path {
            Some(p) => WdbxClient::connect_tcp_with_key(&url, ClientKey::load(p).unwrap()).await,
            None => WdbxClient::connect_tcp(&url).await,
        };
        if let Ok(c) = res {
            return c;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("could not connect to {addr}");
}

fn is_auth_failure(e: &WdbxError) -> bool {
    matches!(e, WdbxError::KeyError(m) if m.starts_with("authentication failed"))
}

#[tokio::test]
async fn tcp_requires_a_valid_token_from_an_authorized_key() {
    let dir = tempfile::tempdir().unwrap();
    let keys_path = dir.path().join("authorized_keys.cbor");
    let good = ClientKey::generate();
    authorize(&keys_path, &good);
    let good_path = dir.path().join("good.key");
    good.save(&good_path).unwrap();
    let stranger_path = dir.path().join("stranger.key");
    ClientKey::generate().save(&stranger_path).unwrap();

    let db = Arc::new(Db::open(dir.path().join("db"), DbOptions::default()).unwrap());
    let metrics = Arc::new(Metrics::default());
    let addr = free_loopback_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let srv = tokio::spawn(wdbx_server::serve_tcp_with(
        db.clone(),
        addr,
        TcpOptions {
            verifier: Arc::new(TokenVerifier::open(&keys_path).unwrap()),
            metrics: Some(metrics.clone()),
        },
        async move {
            let _ = rx.await;
        },
    ));

    let authed = connect_tcp_retry(addr, Some(&good_path)).await;
    let blk = authed
        .put_block(BlockDraft::simple("tcp", "with token", current_unix_ms()))
        .await
        .unwrap();
    assert_eq!(
        authed.get_block(blk.block_id).await.unwrap().unwrap().text,
        "with token"
    );

    let anonymous = connect_tcp_retry(addr, None).await;
    let err = anonymous.stats().await.unwrap_err();
    assert!(is_auth_failure(&err), "{err}");

    let stranger = connect_tcp_retry(addr, Some(&stranger_path)).await;
    let err = stranger.stats().await.unwrap_err();
    assert!(is_auth_failure(&err), "{err}");

    let m = authed.metrics().await.unwrap();
    assert!(m.auth_failures >= 2, "{m:?}");
    let put = &m.methods["/wdbx.v1.MemoryService/PutBlock"];
    assert_eq!(put.requests, 1);
    assert_eq!(put.errors, 0);
    assert!(m.methods["/wdbx.v1.MemoryService/Stats"].errors >= 2);

    let _ = tx.send(());
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn tcp_refuses_non_loopback_and_empty_allowlists() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Db::open(dir.path().join("db"), DbOptions::default()).unwrap());
    let keys_path = dir.path().join("authorized_keys.cbor");

    let empty = Arc::new(TokenVerifier::open(&keys_path).unwrap());
    let err = wdbx_server::serve_tcp_with(
        db.clone(),
        free_loopback_addr(),
        TcpOptions {
            verifier: empty,
            metrics: None,
        },
        async {},
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("no authorized keys"), "{err}");

    authorize(&keys_path, &ClientKey::generate());
    let err = wdbx_server::serve_tcp_with(
        db,
        "0.0.0.0:0".parse().unwrap(),
        TcpOptions {
            verifier: Arc::new(TokenVerifier::open(&keys_path).unwrap()),
            metrics: None,
        },
        async {},
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("non-loopback"), "{err}");
}

#[tokio::test]
async fn uds_rejects_peers_outside_the_uid_allowlist() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Db::open(dir.path().join("db"), DbOptions::default()).unwrap());
    let sock = dir.path().join("w.sock");
    let metrics = Arc::new(Metrics::default());
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let srv = tokio::spawn(wdbx_server::serve_uds_with(
        db,
        sock.clone(),
        UdsOptions {
            // A uid that is certainly not ours.
            allowed_uids: Some(vec![u32::MAX - 7]),
            verifier: None,
            metrics: Some(metrics.clone()),
        },
        async move {
            let _ = rx.await;
        },
    ));
    wait_for_socket(&sock).await;
    let outcome = match WdbxClient::connect_uds(&sock).await {
        Ok(c) => tokio::time::timeout(Duration::from_secs(5), c.stats())
            .await
            .map(|r| r.is_err())
            .unwrap_or(true),
        Err(_) => true,
    };
    assert!(outcome, "a disallowed peer must not get a response");
    assert!(metrics.snapshot(0, 0).rejected_peers >= 1);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let _ = tx.send(());
    srv.await.unwrap().unwrap();
}

#[tokio::test]
async fn uds_can_also_require_tokens_and_reports_health() {
    let dir = tempfile::tempdir().unwrap();
    let keys_path = dir.path().join("authorized_keys.cbor");
    let good = ClientKey::generate();
    authorize(&keys_path, &good);
    let good_for_client = key_copy(dir.path(), &good, "good.key");
    let db = Arc::new(Db::open(dir.path().join("db"), DbOptions::default()).unwrap());
    db.put_block(BlockDraft::simple("c", "seed", 1)).unwrap();
    let sock = dir.path().join("w.sock");
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let srv = tokio::spawn(wdbx_server::serve_uds_with(
        db.clone(),
        sock.clone(),
        UdsOptions {
            allowed_uids: None,
            verifier: Some(Arc::new(TokenVerifier::open(&keys_path).unwrap())),
            metrics: None,
        },
        async move {
            let _ = rx.await;
        },
    ));
    wait_for_socket(&sock).await;

    let anon = WdbxClient::connect_uds(&sock).await.unwrap();
    assert!(is_auth_failure(&anon.stats().await.unwrap_err()));

    let authed = WdbxClient::connect_uds_with_key(&sock, good_for_client)
        .await
        .unwrap();
    let h = authed.health_report().await.unwrap();
    assert!(h.ok);
    assert_eq!(h.head_seq, 1);
    assert_eq!(h.total_blocks, 1);
    assert_eq!(h.wal_head_hash, db.stats().wal_head_hash.to_vec());

    let _ = tx.send(());
    srv.await.unwrap().unwrap();
}

/// Revoking a key must end that client's already-open `StreamWal`, not only refuse new calls.
#[tokio::test]
async fn revoking_a_key_ends_its_open_wal_stream() {
    let dir = tempfile::tempdir().unwrap();
    let keys_path = dir.path().join("authorized_keys.cbor");
    let good = ClientKey::generate();
    let key_id = good.key_id().to_owned();
    authorize(&keys_path, &good);
    let good_for_client = key_copy(dir.path(), &good, "good.key");
    let db = Arc::new(Db::open(dir.path().join("db"), DbOptions::default()).unwrap());
    db.put_block(BlockDraft::simple("c", "seed", 1)).unwrap();
    let sock = dir.path().join("w.sock");
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let srv = tokio::spawn(wdbx_server::serve_uds_with(
        db.clone(),
        sock.clone(),
        UdsOptions {
            allowed_uids: None,
            verifier: Some(Arc::new(TokenVerifier::open(&keys_path).unwrap())),
            metrics: None,
        },
        async move {
            let _ = rx.await;
        },
    ));
    wait_for_socket(&sock).await;
    let authed = WdbxClient::connect_uds_with_key(&sock, good_for_client)
        .await
        .unwrap();
    let mut stream = authed.stream_wal(1, [0u8; 32]).await.unwrap();
    let first = stream.message().await.unwrap().expect("the seed frames");
    assert!(!first.frames.is_empty());

    let mut ak = AuthorizedKeys::load(&keys_path).unwrap();
    assert!(ak.revoke(&key_id));
    ak.save(&keys_path).unwrap();

    let ended = tokio::time::timeout(Duration::from_secs(3), stream.message())
        .await
        .expect("the stream must end once its key is revoked");
    let status = ended.expect_err("a revoked key's stream ends with an error status");
    assert!(
        matches!(
            status.code(),
            tonic::Code::Unauthenticated | tonic::Code::PermissionDenied
        ),
        "{status:?}"
    );

    let _ = tx.send(());
    srv.await.unwrap().unwrap();
}
