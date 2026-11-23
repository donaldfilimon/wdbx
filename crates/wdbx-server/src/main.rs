use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use wdbx::{Db, DbOptions};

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

    #[arg(long)]
    listen: Option<SocketAddr>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args = Args::parse();
    let data_dir = args.data_dir.unwrap_or_else(default_wdbx_home);
    let socket = args.socket.unwrap_or_else(|| data_dir.join("wdbx.sock"));

    let db = Arc::new(Db::open(&data_dir, DbOptions::default())?);
    eprintln!(
        "wdbxd ready on {} (head_seq={}, shards={})",
        socket.display(),
        db.stats().head_seq,
        db.stats().num_shards
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        let _ = tx.send(true);
    });

    if let Some(addr) = args.listen {
        let mut rx1 = rx.clone();
        let mut rx2 = rx;
        let db1 = db.clone();
        let h1 = tokio::spawn(async move {
            wdbx_server::serve_uds(db1, socket, async move {
                let _ = rx1.changed().await;
            })
            .await
        });
        let h2 = tokio::spawn(async move {
            wdbx_server::serve_tcp(db, addr, async move {
                let _ = rx2.changed().await;
            })
            .await
        });
        let (r1, r2) = tokio::join!(h1, h2);
        r1??;
        r2??;
    } else {
        let mut rx1 = rx;
        wdbx_server::serve_uds(db, socket, async move {
            let _ = rx1.changed().await;
        })
        .await?;
    }

    Ok(())
}

fn default_wdbx_home() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library/Application Support/wdbx")
}
