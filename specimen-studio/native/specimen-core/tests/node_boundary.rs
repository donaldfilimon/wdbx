//! CH01 / CH02 / CH04 / CH26. The default text-v2 product path under a
//! native host, using the same workload and expected results as WASM.
use serde_json::{Value, json};
use specimen_core::{
    canonical::CanonicalConfig,
    engine::{self, rows, text},
    host::NativeHost,
    persistence::Store,
};
use specimen_kernel::{
    host::Host,
    mutate::{self, NodeInput},
    neural::Network,
};
use std::{cell::RefCell, sync::atomic::AtomicBool};

fn add(
    host: &Host<'_>,
    state: &Value,
    pattern: &str,
    action: &str,
) -> specimen_core::Result<Value> {
    mutate::add_node(
        host,
        state,
        &NodeInput {
            name: "Reading".into(),
            pattern: pattern.into(),
            action: action.into(),
            ..Default::default()
        },
        None,
    )
}

fn count(cycle: &Value, phase: &str) -> Value {
    rows(cycle, "trace")
        .iter()
        .find(|s| s["phase"] == phase)
        .unwrap()["count"]
        .clone()
}

#[test]
fn ch01_ch02_ch04_ch26_shared_address_never_grants_a_vote_or_feedback() {
    let case: Value =
        serde_json::from_str(include_str!("../../../conformance/node-boundary.json")).unwrap();
    let native = NativeHost::new();
    let h = native.host();
    let mut state = mutate::seed(&h);
    for k in ["nodes", "attachments", "resources"] {
        state[k] = json!([]);
    }
    assert_eq!(state["settings"]["entryLimit"], case["entryCapacity"]);
    state["settings"]["voteThreshold"] = case["threshold"].clone();
    state["settings"]["chunkSize"] = case["chunkSize"].clone();
    let capacity = case["entryCapacity"].as_u64().unwrap();

    // R01–04. The limit counts entries of one node. An exact duplicate
    // or a full-table insertion must not overwrite its first original.
    state = add(&h, &state, "station 0", "Reading 0").unwrap();
    let primary = text(&state["nodes"][0], "ref").to_owned();
    for n in 1..capacity {
        state = mutate::add_entry(
            &h,
            &state,
            &primary,
            &format!("station {n}"),
            &format!("Reading {n}"),
        )
        .unwrap();
    }
    let originals = state["nodes"][0]["entries"].clone();
    assert!(
        mutate::add_entry(&h, &state, &primary, "station 20", "Reading 20")
            .unwrap_err()
            .message
            .contains("full")
    );
    assert!(add(&h, &state, text(&case, "input"), "wrong original").is_err());
    for n in capacity..=case["lastStation"].as_u64().unwrap() {
        state = add(&h, &state, &format!("station {n}"), &format!("Reading {n}")).unwrap();
    }
    state = add(&h, &state, text(&case, "alias"), text(&case, "aliasAction")).unwrap();
    let last = state["nodes"].as_array_mut().unwrap().last_mut().unwrap();
    last["strength"] = json!(1);
    let alias = text(last, "ref").to_owned();
    assert_ne!(alias, primary);
    let nodes = rows(&state, "nodes");
    assert_eq!(json!(nodes.len()), case["expectedNodes"]);
    assert!(
        nodes
            .iter()
            .all(|n| n["patternId"] == nodes[0]["patternId"])
    );
    assert_eq!(nodes[0]["entries"], originals);

    // R13 and I06. Every candidate is visited, but a different original
    // is not sufficient for a passing comparison.
    let run = |state: &Value, input: &str| {
        let covered = RefCell::new(Vec::new());
        let (next, cycle) = engine::cycle(
            &h,
            state,
            input,
            &Network::default(),
            &AtomicBool::new(false),
            &|step| {
                if let Some(n) = step["covered"].as_u64() {
                    covered.borrow_mut().push(n);
                }
            },
        )
        .unwrap();
        assert_eq!(json!(covered.into_inner()), case["checkpoints"]);
        assert_eq!(count(&cycle, "Retrieve"), case["expectedCandidates"]);
        assert_eq!(count(&cycle, "Index Rafts"), case["expectedCandidates"]);
        (next, cycle)
    };
    let (_, absent) = run(&state, text(&case, "missing"));
    assert_eq!(absent["status"], "unmatched");
    assert!(rows(&absent, "votes").is_empty());
    assert!(rows(&absent["segments"][0], "contributors").is_empty());

    let (mut next, cycle) = run(&state, text(&case, "input"));
    assert_eq!(rows(&cycle, "votes").len(), 2);
    assert_eq!(rows(&cycle, "segments").len(), 2);
    let mut selected = None;
    for (ref_id, action) in [(&primary, "primaryAction"), (&alias, "aliasAction")] {
        let vote = rows(&cycle, "votes")
            .iter()
            .find(|vote| vote["nodeRef"] == *ref_id)
            .unwrap();
        let segment = rows(&cycle, "segments")
            .iter()
            .find(|s| s["text"] == case[action])
            .unwrap();
        assert_eq!(vote["confidence"], 100.0);
        assert_eq!(vote["evidence"]["jitter"], 0.0);
        assert_eq!(segment["contributors"], json!([ref_id]));
        assert_eq!(segment["sourceVotes"], json!([vote["id"]]));
        if ref_id == &alias {
            selected = Some(text(segment, "color"));
        }
    }
    let color = selected.unwrap();
    next["settings"]["seed"] = json!(1); // lands the single selected coin
    let temp = tempfile::tempdir().unwrap();
    let open = || Store::open_with_canonical(temp.path(), CanonicalConfig::default()).unwrap();
    let mut store = open();
    store.edit(0, next.clone()).unwrap();
    let (changed, _) = mutate::feedback(&h, &next, text(&cycle, "id"), false, Some(color)).unwrap();
    assert_eq!(rows(&changed, "nodes"), &nodes[..nodes.len() - 1]);
    assert!(mutate::feedback(&h, &changed, text(&cycle, "id"), false, Some(color)).is_err());
    store.edit(1, changed.clone()).unwrap();
    drop(store);

    let reopened = open();
    assert_eq!(reopened.snapshot.specimen, changed);
    let rebuilt = reopened.rebuild_from_ledger().unwrap();
    assert!(rebuilt.is_complete());
    assert_eq!(rebuilt.document, Some(changed));
    assert_eq!(rebuilt.tombstones.len(), 1);
    assert_eq!(rebuilt.tombstones[0]["node"]["ref"], alias);
    assert!(reopened.forget_agreement().unwrap().agrees());
    assert_eq!(reopened.snapshot.specimen["nodes"][0]["entries"], originals);
}
