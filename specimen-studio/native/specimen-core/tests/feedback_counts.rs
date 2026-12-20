//! Check the command reply and durable activity entry against real strength changes.
use serde_json::json;
use specimen_core::{engine, host::NativeHost, persistence::Store};
use specimen_kernel::{
    command::{Parsed, apply, parse},
    mutate,
    neural::Network,
};
use std::sync::atomic::AtomicBool;

#[test]
fn feedback_counts_only_effective_changes_and_rejects_retries_after_reopen() {
    let native = NativeHost::new();
    let host = native.host();
    for (line, start, expected) in [
        ("/right", 10, Some(10)),
        ("/right", 9, Some(10)),
        ("/wrong", 10, Some(9)),
        ("/wrong", 1, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut specimen = mutate::seed(&host);
        let node = specimen["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|n| n["name"] == "Calculate")
            .unwrap();
        node["strength"] = json!(start);
        let id = node["ref"].clone();
        let (mut before, cycle) = engine::cycle(
            &host,
            &specimen,
            "2+2",
            &Network::default(),
            &AtomicBool::new(false),
            &|_| {},
        )
        .unwrap();
        assert_eq!(cycle["segments"][0]["contributors"], json!([id]));
        before["settings"]["seed"] = json!(1);
        store.edit(0, before.clone()).unwrap();
        let Parsed::Command { command } = parse(line).unwrap() else {
            panic!("expected feedback command");
        };
        let result = apply(&host, &before, None, *command.clone()).unwrap();
        let changed = usize::from(expected != Some(start));
        assert_eq!(
            result.message,
            format!("{changed} of 1 contributors changed strength after independent coin flips.")
        );
        store.edit(1, result.state.clone()).unwrap();
        drop(store);
        let reopened = Store::open(dir.path()).unwrap().snapshot;
        let state = &reopened.specimen;
        assert_eq!(reopened.revision, 2);
        assert_eq!(state, &result.state);
        let current = engine::rows(state, "nodes")
            .iter()
            .find(|n| n["ref"] == id)
            .map(|n| n["strength"].as_f64().unwrap());
        assert_eq!(current, expected.map(f64::from));
        assert_eq!(state["settings"]["seed"], 1082269761);
        assert_eq!(state["events"][0]["detail"], result.message);
        assert_eq!(state["history"][0]["feedback"], json!(["all"]));
        let retry = apply(&host, state, None, *command).unwrap_err();
        assert_eq!(retry.code, "Invalid");
        assert!(retry.message.contains("already applied"));
        let again = Store::open(dir.path()).unwrap().snapshot;
        assert_eq!(again.revision, 2);
        assert_eq!(again.specimen, reopened.specimen);
        println!(
            "{line}: {start} -> {current:?}, {}, retry refused",
            result.message
        );
    }
}
