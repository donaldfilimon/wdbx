//! Offline integration witness. Input is the actual browser download on stdin.
//! The child only writes a new, disposable subdirectory of the test profile.
use serde_json::{Value, json};
use specimen_core::{engine, host::NativeHost, persistence::Store};
use specimen_kernel::{import_adapt::adapt_import, mutate, neural::Network};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

const LOST_REPLY: i32 = 75;
const PROMPT: &str = "imagine a red circle";

fn commit(root: &Path, text: &str) -> ! {
    std::fs::create_dir(root).unwrap();
    let mut store = Store::open(root).unwrap();
    let native = NativeHost::new();
    let host = native.host();
    let before = store.edit(0, mutate::seed(&host)).unwrap();
    let incoming = adapt_import(&host, text, "workspace.json").unwrap();
    let decoder = incoming.network.expect("missing decoder");
    assert_ne!(decoder, before.network);
    // A stale user confirmation must not replace either half.
    let refusal = store
        .replace_with_network(0, incoming.specimen.clone(), Some(decoder.clone()))
        .unwrap_err();
    assert_eq!(refusal.code, "StaleRevision");
    assert_eq!(store.snapshot.revision, before.revision);
    assert_eq!(store.snapshot.network, before.network);
    assert_eq!(store.snapshot.specimen, before.specimen);
    store
        .replace_with_network(before.revision, incoming.specimen, Some(decoder))
        .unwrap();
    // No return value, no Store drop and no second write after admission.
    std::process::exit(LOST_REPLY)
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    assert_eq!(args.next().unwrap(), "--profile");
    let profile = std::path::PathBuf::from(args.next().unwrap());
    let mut text = String::new();
    std::io::stdin()
        .take(20 * 1024 * 1024 + 1)
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.len() <= 20 * 1024 * 1024);
    if let Some(action) = args.next() {
        assert_eq!(action, "--commit");
        commit(&profile.join("store-case"), &text);
    }
    let case = tempfile::tempdir_in(profile).unwrap();
    let mut writer = Command::new(std::env::current_exe().unwrap())
        .arg("--profile")
        .arg(case.path())
        .arg("--commit")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert_eq!(writer.wait().unwrap().code(), Some(LOST_REPLY));

    let expected: Value = serde_json::from_str(&text).unwrap();
    let network: Network = serde_json::from_value(expected["network"].clone()).unwrap();
    let mut store = Store::open(case.path().join("store-case")).unwrap();
    assert_eq!(store.snapshot.revision, 2);
    assert_eq!(store.snapshot.specimen, expected["specimen"]);
    assert_eq!(store.snapshot.network, network);
    let replay = store
        .replace_with_network(1, expected["specimen"].clone(), Some(network))
        .unwrap_err();
    assert_eq!(replay.code, "StaleRevision");
    let saved = &store.snapshot;
    let native = NativeHost::new();
    let cycle = |decoder: &Network| {
        engine::cycle(
            &native.host(),
            &saved.specimen,
            PROMPT,
            decoder,
            &AtomicBool::new(false),
            &|_| {},
        )
        .unwrap()
        .1
    };
    let answer = cycle(&saved.network);
    assert_eq!(answer["status"], "complete");
    assert_ne!(
        answer["visual"]["brightnessArray"],
        cycle(&Network::default())["visual"]["brightnessArray"]
    );
    let segment = &answer["segments"][0];
    assert_eq!(segment["sourceVotes"], json!([answer["votes"][0]["id"]]));
    assert_eq!(
        segment["contributors"],
        json!([answer["votes"][0]["nodeRef"]])
    );
    println!(
        "{}",
        json!({
            "file":specimen_core::digest(text.as_bytes()),
            "revision":saved.revision, "layers": saved.network.layers.len(),
            "answer":{"text":segment["text"],"contributors":segment["contributors"],"brightness":answer["visual"]["brightnessArray"]}
        })
    );
}
