//! Runs the built `wdbxd` binary the way README.md's "Operating `wdbxd`" section does.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// A temporary directory owned by one test, removed on drop. (std only, so this crate needs no
/// extra dev-dependency.)
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let path = std::env::temp_dir().join(format!("wdbxd-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A running `wdbxd`, killed and reaped if a test fails before stopping it.
struct Daemon(Option<Child>);

impl Daemon {
    fn start(args: &[&std::ffi::OsStr]) -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_wdbxd"))
            .args(args)
            .env_remove("WDBX_HOME")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn wdbxd");
        Self(Some(child))
    }

    fn pid(&self) -> u32 {
        self.0.as_ref().unwrap().id()
    }

    /// Waits up to `limit` for exit; returns the status and everything written to stderr.
    fn wait(mut self, limit: Duration) -> (ExitStatus, String) {
        let mut child = self.0.take().unwrap();
        let deadline = Instant::now() + limit;
        loop {
            if child.try_wait().unwrap().is_some() {
                let out = child.wait_with_output().unwrap();
                return (
                    out.status,
                    String::from_utf8_lossy(&out.stderr).into_owned(),
                );
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let out = child.wait_with_output().unwrap();
                panic!(
                    "wdbxd did not exit within {limit:?}; stderr:\n{}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_for(path: &Path, limit: Duration) {
    let deadline = Instant::now() + limit;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn serves_an_owner_only_socket_and_stops_cleanly_on_sigterm() {
    let dir = TempDir::new("uds");
    let store = dir.0.join("store");
    let sock = dir.0.join("w.sock");
    let daemon = Daemon::start(&[
        "--data-dir".as_ref(),
        store.as_os_str(),
        "--socket".as_ref(),
        sock.as_os_str(),
    ]);

    wait_for(&sock, Duration::from_secs(20));
    // wdbxd binds, then chmods to 0600; the peer-uid check covers the moment in between, so the
    // guarantee is that the socket becomes owner-only promptly, not at the instant it appears.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mode = loop {
        let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        if mode == 0o600 || Instant::now() > deadline {
            break mode;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(mode, 0o600, "socket mode {mode:o}");
    let sent = Command::new("kill")
        .args(["-TERM", &daemon.pid().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let (status, stderr) = daemon.wait(Duration::from_secs(20));

    assert!(status.success(), "exit {status}; stderr:\n{stderr}");
    assert!(stderr.contains("wdbxd starting on"), "{stderr}");
    assert!(stderr.contains("stopped cleanly"), "{stderr}");
    assert!(store.join("wal").is_dir(), "store created at --data-dir");
}

#[test]
fn tcp_listen_without_authorized_keys_refuses_to_start() {
    let dir = TempDir::new("tcp");
    let store = dir.0.join("store");
    let sock = dir.0.join("w.sock");
    let daemon = Daemon::start(&[
        "--data-dir".as_ref(),
        store.as_os_str(),
        "--socket".as_ref(),
        sock.as_os_str(),
        "--listen".as_ref(),
        "127.0.0.1:0".as_ref(),
    ]);

    let (status, stderr) = daemon.wait(Duration::from_secs(20));

    assert!(!status.success(), "started without keys; stderr:\n{stderr}");
    assert!(stderr.contains("no authorized keys"), "{stderr}");
}

#[test]
fn leader_pubkey_without_replica_of_refuses_to_start() {
    let dir = TempDir::new("pubkey");
    let store = dir.0.join("store");
    let sock = dir.0.join("w.sock");
    let daemon = Daemon::start(&[
        "--data-dir".as_ref(),
        store.as_os_str(),
        "--socket".as_ref(),
        sock.as_os_str(),
        "--leader-pubkey".as_ref(),
        "00".repeat(32).as_ref(),
    ]);

    let (status, stderr) = daemon.wait(Duration::from_secs(20));

    assert!(!status.success(), "started as a leader; stderr:\n{stderr}");
    assert!(stderr.contains("--replica-of"), "{stderr}");
    assert!(!store.join("wal").exists(), "no store may be created");
}
