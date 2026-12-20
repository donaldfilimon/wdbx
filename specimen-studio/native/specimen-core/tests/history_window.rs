//! CH26 row 7 / S43. Match the browser UI with real native store reopens.
use serde_json::{Value, json};
use specimen_core::{engine, host::NativeHost, persistence::Store};
use specimen_kernel::{mutate, neural::Network};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

fn verify_answer(cycle: &Value, expected: &str, past: &BTreeMap<String, Value>) {
    assert_eq!(cycle["status"], "complete");
    let answer = cycle["segments"][0]["text"].as_str().unwrap();
    if let Some((kind, key)) = expected.split_once(':') {
        let stamp = |r: &Value| {
            format!(
                "{}: {}",
                r["createdAt"].as_str().unwrap(),
                r["input"].as_str().unwrap()
            )
        };
        assert!(answer.ends_with(&stamp(&past[key])), "{answer}");
        if kind == "previous" {
            assert!(answer.contains("Previous input at "));
        } else {
            assert_eq!(kind, "pin");
            for (id, item) in past {
                if id != key {
                    assert!(!answer.contains(&stamp(item)), "{answer}");
                }
            }
        }
    } else {
        assert_eq!(answer, expected);
    }
}

#[test]
fn ch26_s43_pins_survive_rolling_overwrite_refusal_and_reopen() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../conformance/history-window-v1.json")).unwrap();
    assert_eq!(fixture["version"], 1);
    let dir = tempfile::tempdir().unwrap();
    let native = NativeHost::new();
    let host = native.host();
    let network = Network::default();
    let mut initial = mutate::seed(&host);
    for key in ["historyLimit", "pinLimit"] {
        initial["settings"][key] = fixture[key].clone();
    }
    let mut store = Store::open(dir.path()).unwrap();
    store.edit(0, initial).unwrap();

    let mut past = BTreeMap::new();
    let mut observed = Vec::new();
    for step in fixture["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|session| session.as_array().unwrap())
    {
        let op = step[0].as_str().unwrap();
        let id = step[1].as_str().unwrap();
        let before = store.snapshot.clone();
        let state = &before.specimen;
        match op {
            "run" => {
                let prompt = &fixture["prompts"][id];
                let (next, cycle) = engine::cycle(
                    &host,
                    state,
                    prompt[0].as_str().unwrap(),
                    &network,
                    &AtomicBool::new(false),
                    &|_| {},
                )
                .unwrap();
                assert_eq!(cycle["input"], prompt[0]);
                verify_answer(&cycle, prompt[1].as_str().unwrap(), &past);
                assert!(past.insert(id.to_owned(), cycle).is_none());
                store.edit(before.revision, next).unwrap();
            }
            "pin" | "unpin" | "refuse" => {
                let changed = mutate::toggle_pin(&host, state, past[id]["id"].as_str().unwrap());
                if op == "refuse" {
                    let error = changed.unwrap_err();
                    assert_eq!(error.code, "Invalid");
                    assert_eq!(error.message, fixture["refusal"]);
                    assert_eq!(store.snapshot.revision, before.revision);
                    assert_eq!(store.snapshot.specimen, before.specimen);
                } else {
                    store.edit(before.revision, changed.unwrap()).unwrap();
                    past.get_mut(id).unwrap()["pinned"] = json!(op == "pin");
                }
            }
            "reopen" => {
                drop(store);
                store = Store::open(dir.path()).unwrap();
                assert_eq!(store.snapshot.revision, before.revision);
                assert_eq!(store.snapshot.specimen, before.specimen);
            }
            _ => panic!("unknown action {op}"),
        }
        let mut history = String::new();
        for row in engine::rows(&store.snapshot.specimen, "history") {
            let (key, original) = past.iter().find(|(_, r)| r["id"] == row["id"]).unwrap();
            assert_eq!(row, original);
            history.push_str(key);
            if row["pinned"] == true {
                history.push('*');
            }
        }
        assert_eq!(history, step[2], "{op} {id}");
        observed.push(history);
    }
    println!("history-window-v1 {}", json!(observed));
}
