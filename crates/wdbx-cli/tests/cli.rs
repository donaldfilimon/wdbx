//! Runs the built `wdbx` binary against a temporary store.
#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const NOTES: &str = r#"[
  {"collection": "notes", "text": "the cat sat on the mat", "vector": [1, 0, 0]},
  {"collection": "notes", "text": "dogs chase cars", "vector": [0, 1, 0]},
  {"collection": "notes", "text": "door code 4321", "vector": [0, 0, 1], "encrypted": true}
]"#;

fn wdbx(store: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wdbx"))
        .arg("--data-dir")
        .arg(store)
        .args(args)
        .env_remove("WDBX_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wdbx");
    let mut pipe = child.stdin.take().expect("stdin pipe");
    if let Some(input) = stdin {
        pipe.write_all(input.as_bytes()).expect("write stdin");
    }
    drop(pipe);
    child.wait_with_output().expect("wait for wdbx")
}

fn stdout_json(out: &Output) -> serde_json::Value {
    assert!(
        out.status.success(),
        "wdbx failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("stdout is JSON")
}

#[test]
fn search_lists_nearest_blocks_with_their_text() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let put = stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));
    let cat_id = put["blocks"][0]["block_id"].as_str().unwrap().to_owned();

    let found = stdout_json(&wdbx(
        &store,
        &["search", "notes", "--vector", "[0.9, 0.1, 0]", "--k", "2"],
        None,
    ));

    let hits = found["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 2, "{found}");
    assert_eq!(hits[0]["block_id"], cat_id.as_str());
    assert_eq!(hits[0]["text"], "the cat sat on the mat");
    assert_eq!(hits[1]["text"], "dogs chase cars");
    assert!(hits[0]["score"].as_f64().unwrap() > hits[1]["score"].as_f64().unwrap());
}

#[test]
fn search_does_not_print_sealed_text() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    let out = wdbx(
        &store,
        &["search", "notes", "--vector", "[0, 0, 1]", "--k", "1"],
        None,
    );
    let found = stdout_json(&out);

    assert_eq!(found["hits"][0]["sealed"], true, "{found}");
    assert!(found["hits"][0]["text"].is_null(), "{found}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("4321"));
}

#[test]
fn search_rejects_a_vector_that_is_not_a_json_array_of_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    let out = wdbx(&store, &["search", "notes", "--vector", "0.9,0.1"], None);

    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--vector"),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn token_keygen_writes_an_owner_only_key_to_a_bare_file_name() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();

    // As in the README: run from the directory that should hold the key.
    let out = Command::new(env!("CARGO_BIN_EXE_wdbx"))
        .args([
            "--data-dir",
            "store",
            "token",
            "keygen",
            "--out",
            "client.key",
        ])
        .current_dir(dir.path())
        .env_remove("WDBX_HOME")
        .output()
        .expect("run wdbx");

    let key = stdout_json(&out);
    assert_eq!(key["public_key"].as_str().unwrap().len(), 64, "{key}");
    let mode = std::fs::metadata(dir.path().join("client.key"))
        .expect("client.key written")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// A replica's store directory, as `wdbxd --replica-of` leaves it before any record arrives.
fn empty_replica_store(dir: &Path) -> std::path::PathBuf {
    let store = dir.join("replica");
    drop(wdbx::Db::open_replica(&store, wdbx::DbOptions::default(), [7u8; 32]).unwrap());
    store
}

#[test]
fn stats_reads_a_replica_directory() {
    let dir = tempfile::tempdir().unwrap();
    let store = empty_replica_store(dir.path());

    let stats = stdout_json(&wdbx(&store, &["stats"], None));

    assert_eq!(stats["total_blocks"], 0, "{stats}");
}

#[test]
fn put_batch_on_a_replica_directory_is_refused_and_points_at_the_leader() {
    let dir = tempfile::tempdir().unwrap();
    let store = empty_replica_store(dir.path());

    let out = wdbx(&store, &["put-batch"], Some(NOTES));

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("writes must go to the leader"), "{stderr}");
    let stats = stdout_json(&wdbx(&store, &["stats"], None));
    assert_eq!(stats["head_seq"], 0, "nothing was written: {stats}");
}

#[test]
fn read_commands_on_a_missing_store_fail_and_create_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("typo");
    let commands: [&[&str]; 7] = [
        &["stats"],
        &["verify"],
        &["dump"],
        &["at", "1"],
        &["search", "notes", "--vector", "[1, 0, 0]"],
        &["gc"],
        &["rewind", "1", "--reason", "typo"],
    ];

    for args in commands {
        let out = wdbx(&store, args, None);

        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("no WDBX store"), "{args:?}: {stderr}");
        assert!(!store.exists(), "{args:?} created {}", store.display());
    }
}

#[test]
fn search_rejects_a_vector_with_a_non_finite_number() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    let out = wdbx(
        &store,
        &["search", "notes", "--vector", "[1e39, 0, 0]"],
        None,
    );

    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("finite"), "{stderr}");
}

#[test]
fn errors_are_printed_as_messages_not_debug_structs() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    let out = wdbx(&store, &["search", "notes", "--vector", "[1, 0]"], None);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("vector dimension mismatch: expected 3, got 2"),
        "{stderr}"
    );
    assert!(!stderr.contains("DimensionMismatch {"), "{stderr}");
}

#[test]
fn every_subcommand_has_a_description_in_help() {
    for args in [&["--help"][..], &["token", "--help"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_wdbx"))
            .args(args)
            .output()
            .expect("run wdbx");
        let help = String::from_utf8_lossy(&out.stdout);
        let commands = help
            .split_once("Commands:\n")
            .map(|(_, rest)| rest.split("\n\n").next().unwrap_or(""))
            .expect("help lists commands");

        let blank: Vec<&str> = commands
            .lines()
            .filter(|l| l.split_whitespace().count() == 1)
            .collect();
        assert!(blank.is_empty(), "{args:?}: no description for {blank:?}");
    }
}

#[test]
fn verify_range_needs_both_ends() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    for args in [&["verify", "--from", "1"][..], &["verify", "--to", "2"][..]] {
        let out = wdbx(&store, args, None);

        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: clap usage error expected"
        );
        assert!(out.stdout.is_empty(), "{args:?} verified anyway");
    }
}

#[test]
fn verify_rejects_a_range_that_checks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    stdout_json(&wdbx(&store, &["put-batch"], Some(NOTES)));

    for args in [
        &["verify", "--from", "2", "--to", "1"][..],
        &["verify", "--from", "1", "--to", "99"][..],
    ] {
        let out = wdbx(&store, args, None);

        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains("range"), "{args:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{args:?} reported a result");
    }
}

#[test]
fn a_directory_with_only_an_empty_wal_is_not_a_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("empty");
    std::fs::create_dir_all(store.join("wal")).unwrap();

    let out = wdbx(&store, &["stats"], None);

    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no WDBX store"));
    assert!(
        !store.join("keys.cbor").exists(),
        "a read command wrote key material"
    );
}

#[test]
fn every_read_command_works_on_a_replica_directory() {
    let dir = tempfile::tempdir().unwrap();
    let store = empty_replica_store(dir.path());
    let reads: [&[&str]; 5] = [
        &["stats"],
        &["verify"],
        &["dump"],
        &["at", "0"],
        &["search", "notes", "--vector", "[1, 0, 0]"],
    ];

    for args in reads {
        let out = wdbx(&store, args, None);

        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn dump_lists_the_whole_log_by_default_and_rejects_an_inverted_range() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let items: Vec<String> = (0..150)
        .map(|i| format!(r#"{{"collection": "n", "text": "note {i}"}}"#))
        .collect();
    stdout_json(&wdbx(
        &store,
        &["put-batch"],
        Some(&format!("[{}]", items.join(","))),
    ));

    let all = wdbx(&store, &["dump"], None);
    assert!(all.status.success());
    assert_eq!(String::from_utf8_lossy(&all.stdout).lines().count(), 150);

    let inverted = wdbx(&store, &["dump", "--from", "5", "--to", "1"], None);
    assert_eq!(inverted.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&inverted.stderr).contains("range"));
}

#[test]
fn replication_key_on_a_missing_store_fails_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("typo");

    let out = wdbx(&store, &["replication-key"], None);

    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no WDBX store"));
    assert!(!store.exists(), "created {}", store.display());
}

#[test]
fn concurrent_token_authorizations_all_land_in_the_allowlist() {
    const N: usize = 16;
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let pubkeys: Vec<String> = (0..N)
        .map(|i| {
            let out = wdbx(
                &store,
                &[
                    "token",
                    "keygen",
                    "--out",
                    &format!("{}/k{i}.key", dir.path().display()),
                ],
                None,
            );
            stdout_json(&out)["public_key"].as_str().unwrap().to_owned()
        })
        .collect();

    let children: Vec<_> = pubkeys
        .iter()
        .map(|pk| {
            Command::new(env!("CARGO_BIN_EXE_wdbx"))
                .arg("--data-dir")
                .arg(&store)
                .args(["token", "authorize", "--pubkey", pk])
                .env_remove("WDBX_HOME")
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn wdbx")
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "authorize failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let listed = stdout_json(&wdbx(&store, &["token", "list"], None));
    assert_eq!(
        listed.as_array().unwrap().len(),
        N,
        "lost authorizations: {listed}"
    );
}
