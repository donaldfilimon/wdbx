use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use wdbx::auth::TokenVerifier;
use wdbx::{Db, DbOptions};
use wdbx_server::ops::Metrics;
use wdbx_server::{TcpOptions, UdsOptions};

#[derive(Debug, Parser)]
#[command(
    name = "wdbxd",
    about = "Standalone WDBX gRPC server (UDS + optional loopback TCP)"
)]
struct Args {
    #[arg(long, env = "WDBX_HOME")]
    data_dir: Option<PathBuf>,

    #[arg(long)]
    socket: Option<PathBuf>,

    /// Loopback TCP address (requires authorized keys; every request must carry a token).
    #[arg(long)]
    listen: Option<SocketAddr>,

    /// Allowlist file of client keys (default `<data-dir>/authorized_keys.cbor`).
    #[arg(long)]
    authorized_keys: Option<PathBuf>,

    /// Unix-socket peer uid allowed to connect (repeatable; default: the socket owner).
    #[arg(long = "allow-uid")]
    allow_uids: Vec<u32>,

    /// Also require tokens on the Unix socket.
    #[arg(long)]
    uds_require_token: bool,

    /// Run as a read-only replica of this leader: a Unix socket path, or `http://127.0.0.1:PORT`.
    #[arg(long, requires = "leader_pubkey")]
    replica_of: Option<String>,

    /// The leader's replication public key (hex; `wdbx replication-key` on the leader prints it).
    #[arg(long, requires = "replica_of")]
    leader_pubkey: Option<String>,

    /// Client key used to authenticate to a TCP leader.
    #[arg(long)]
    leader_client_key: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args = Args::parse();
    let data_dir = args.data_dir.unwrap_or_else(default_wdbx_home);
    let socket = args.socket.unwrap_or_else(|| data_dir.join("wdbx.sock"));
    let keys_path = args
        .authorized_keys
        .unwrap_or_else(|| data_dir.join("authorized_keys.cbor"));

    let db = Arc::new(match (&args.replica_of, &args.leader_pubkey) {
        (Some(_), Some(pk)) => {
            let bytes = hex::decode(pk.trim())?;
            let pin: [u8; 32] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| "--leader-pubkey must be 32 bytes of hex")?;
            Db::open_replica(&data_dir, DbOptions::default(), pin)?
        }
        _ => Db::open(&data_dir, DbOptions::default())?,
    });
    let metrics = Arc::new(Metrics::default());
    let verifier = if args.listen.is_some() || args.uds_require_token {
        Some(Arc::new(TokenVerifier::open(&keys_path)?))
    } else {
        None
    };
    let role = if db.is_replica() {
        "replica".to_owned()
    } else {
        // Created under this process's store lock; replicas pin this key.
        let id = wdbx::replica::ReplicationIdentity::load_or_create(&data_dir)?;
        format!(
            "leader, replication_pubkey={}",
            hex::encode(id.public_key())
        )
    };
    eprintln!(
        "wdbxd starting on {} ({role}, head_seq={}, shards={})",
        socket.display(),
        db.stats().head_seq,
        db.stats().num_shards
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        let _ = tx.send(true);
    });
    let stopped = |mut rx: tokio::sync::watch::Receiver<bool>| async move {
        let _ = rx.changed().await;
    };

    if let Some(leader) = args.replica_of.clone() {
        let replica = db.clone();
        let key_path = args.leader_client_key.clone();
        let rx_rep = rx.clone();
        tokio::spawn(async move {
            let mut backoff = std::time::Duration::from_millis(200);
            loop {
                if *rx_rep.borrow() {
                    return;
                }
                let client = connect_leader(&leader, key_path.as_deref()).await;
                let res = match client {
                    Ok(c) => {
                        wdbx_client::run_replica(replica.clone(), &c, stopped(rx_rep.clone())).await
                    }
                    Err(e) => Err(e),
                };
                match res {
                    Ok(()) => return,
                    Err(e) => {
                        eprintln!("wdbxd replica: {e}; retrying in {backoff:?}");
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(std::time::Duration::from_secs(10));
                    }
                }
            }
        });
    }

    let uds = wdbx_server::serve_uds_with(
        db.clone(),
        socket,
        UdsOptions {
            allowed_uids: (!args.allow_uids.is_empty()).then_some(args.allow_uids),
            verifier: if args.uds_require_token {
                verifier.clone()
            } else {
                None
            },
            metrics: Some(metrics.clone()),
        },
        stopped(rx.clone()),
    );
    let result = if let Some(addr) = args.listen {
        let tcp = wdbx_server::serve_tcp_with(
            db.clone(),
            addr,
            TcpOptions {
                verifier: verifier.expect("verifier exists when --listen is set"),
                metrics: Some(metrics),
            },
            stopped(rx),
        );
        // Either listener failing (e.g. bind error) stops the daemon instead of limping on.
        tokio::try_join!(uds, tcp).map(|_| ())
    } else {
        uds.await
    };

    // Graceful shutdown: make everything durable and leave a checkpoint for a fast reopen.
    db.flush()?;
    db.checkpoint_now()?;
    eprintln!("wdbxd stopped cleanly (head_seq={})", db.stats().head_seq);
    result
}

async fn connect_leader(
    leader: &str,
    key_path: Option<&std::path::Path>,
) -> wdbx::Result<wdbx_client::WdbxClient> {
    if leader.starts_with("http://") || leader.starts_with("https://") {
        match key_path {
            Some(p) => {
                wdbx_client::WdbxClient::connect_tcp_with_key(
                    leader,
                    wdbx::auth::ClientKey::load(p)?,
                )
                .await
            }
            None => wdbx_client::WdbxClient::connect_tcp(leader).await,
        }
    } else {
        wdbx_client::WdbxClient::connect_uds(leader).await
    }
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn default_wdbx_home() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library/Application Support/wdbx")
}
