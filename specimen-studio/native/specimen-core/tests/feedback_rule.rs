//! Match the real native command path to frozen legacy and versioned projections.
use serde_json::{Value, json};
use specimen_core::{
    engine::{self, rows, text},
    host::NativeHost,
    persistence::Store,
};
use specimen_kernel::{
    command::{self, Applied, Parsed},
    host::Host,
    import_adapt::adapt_import,
    mutate,
    neural::Network,
};
use std::sync::atomic::AtomicBool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../conformance/feedback-draw-v2.json")).unwrap()
}

fn documents(host: &Host<'_>) -> [(&'static str, Value); 2] {
    let legacy = adapt_import(
        host,
        include_str!("../../../conformance/starter.json"),
        "starter.json",
    )
    .unwrap()
    .specimen;
    assert!(legacy.get("feedbackRule").is_none());
    let starter = mutate::seed(host);
    assert_eq!(starter["feedbackRule"], fixture()["rule"]);
    [("legacy", legacy), ("current", starter)]
}

fn answer(host: &Host<'_>, specimen: &Value, prompt: &str) -> Value {
    engine::cycle(
        host,
        specimen,
        prompt,
        &Network::default(),
        &AtomicBool::new(false),
        &|_| {},
    )
    .unwrap()
    .0
}

fn apply(host: &Host<'_>, state: &Value, line: &str) -> specimen_core::Result<Applied> {
    let Parsed::Command { command } = command::parse(line)? else {
        panic!("expected feedback");
    };
    command::apply(host, state, None, *command)
}

#[test]
fn both_orders_and_single_answers_follow_the_saved_feedback_rule() {
    let native = NativeHost::new();
    let host = native.host();
    let fixture = fixture();
    for (version, original) in documents(&host) {
        for input in ["2+2", "hello; 2+2", "2+2; hello"] {
            let mut state = answer(&host, &original, input);
            assert_eq!(state.get("feedbackRule"), original.get("feedbackRule"));
            let refs: Vec<_> = rows(&state["history"][0], "segments")
                .iter()
                .map(|s| s["contributors"][0].clone())
                .collect();
            assert_eq!(refs.len(), input.split(';').count());
            for row in rows(&fixture, "cases") {
                state["settings"]["seed"] = row["seed"].clone();
                mutate::validate_settings(&state["settings"]).unwrap();
                for (line, sign) in [("/right", 1.), ("/wrong", -1.)] {
                    let result = apply(&host, &state, line).unwrap();
                    let next = result.state;
                    let expected = if refs.len() == 1 { "once" } else { "twice" };
                    assert_eq!(next["settings"]["seed"], row[expected]);
                    assert_eq!(rows(&state, "nodes").len(), rows(&next, "nodes").len());
                    for (before, after) in rows(&state, "nodes").iter().zip(rows(&next, "nodes")) {
                        assert_eq!(before["ref"], after["ref"]);
                        let Some(index) = refs.iter().position(|id| *id == before["ref"]) else {
                            assert_eq!(before, after);
                            continue;
                        };
                        let delta = sign * row[version][index].as_f64().unwrap();
                        assert_eq!(
                            after["strength"].as_f64().unwrap(),
                            before["strength"].as_f64().unwrap() + delta,
                            "{version} {line} {input} seed {} contributor {index}",
                            row["seed"]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn repeated_green_contributor_replays_once_after_portable_and_cold_reopen() {
    let native = NativeHost::new();
    let host = native.host();
    let fixture = fixture();
    for (version, original) in documents(&host) {
        let mut state = answer(&host, &original, text(&fixture, "repeatedGreen"));
        let green: Vec<_> = rows(&state["history"][0], "segments")
            .iter()
            .filter(|s| s["color"] == "green")
            .collect();
        assert_eq!(green.len(), 2);
        let calc = rows(&state, "nodes")
            .iter()
            .position(|n| n["name"] == "Calculate")
            .unwrap();
        for part in green {
            assert_eq!(part["contributors"], json!([state["nodes"][calc]["ref"]]));
        }
        for row in &rows(&fixture, "cases")[..2] {
            state["settings"]["seed"] = row["seed"].clone();
            let temp = tempfile::tempdir().unwrap();
            let archive = temp.path().join("earlier.wdbxspecimen");
            let mut source = Store::open(temp.path().join("source")).unwrap();
            let network = Network::default();
            let paired = json!({"schema":"wdbx.native.v2","specimen":state,"network":network});
            let opened = adapt_import(&host, &paired.to_string(), "paired.json").unwrap();
            assert_eq!(opened.network.as_ref(), Some(&network));
            assert_eq!(opened.specimen, state);
            source
                .replace_with_network(0, opened.specimen, opened.network)
                .unwrap();
            source.export(&archive).unwrap();
            drop(source);
            let destination = temp.path().join("destination");
            let mut store = Store::open(&destination).unwrap();
            let imported = store.import(&archive, 0).unwrap();
            assert_eq!(imported.specimen, state);
            assert_eq!(imported.network, network);
            let restored = &imported.specimen;
            let hit = row[version][0].as_f64().unwrap();
            let result = apply(&host, restored, "/right green").unwrap();
            let next = result.state;
            assert_eq!(next["settings"]["seed"], row["once"]);
            assert_eq!(next["history"][0]["feedback"], json!(["green"]));
            for (i, node) in rows(restored, "nodes").iter().enumerate() {
                if i == calc {
                    assert_eq!(next["nodes"][i]["strength"].as_f64(), Some(6. + hit));
                } else {
                    assert_eq!(&next["nodes"][i], node);
                }
            }
            store.edit(1, next.clone()).unwrap();
            drop(store);
            let saved = Store::open(&destination).unwrap().snapshot;
            assert_eq!(saved.specimen, next);
            for retry in ["/right green", "/wrong", "/wrong amber"] {
                let refusal = apply(&host, &saved.specimen, retry).unwrap_err();
                assert!(refusal.message.contains("already"));
            }
            assert_eq!(Store::open(&destination).unwrap().snapshot.revision, 2);
            println!(
                "{version} seed {} repeated green {hit} hit(s), next {}",
                row["seed"], row["once"]
            );
        }
    }
}

#[test]
fn unknown_feedback_rule_is_refused_before_edit_or_recovery() {
    let native = NativeHost::new();
    let host = native.host();
    let state = answer(&host, &mutate::seed(&host), "2+2");
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    store.edit(0, state.clone()).unwrap();
    for marker in [json!("coin-v3"), json!(2), Value::Null] {
        let mut bad = state.clone();
        bad["feedbackRule"] = marker;
        let raw = serde_json::to_vec(&bad).unwrap();
        let paired = json!({"schema":"wdbx.native.v2","specimen":bad,"network":Network::default()});
        for error in [
            apply(&host, &bad, "/right").unwrap_err(),
            adapt_import(&host, &paired.to_string(), "paired.json").unwrap_err(),
            store.edit(1, bad.clone()).unwrap_err(),
            store
                .replace_with_network(1, bad.clone(), None)
                .unwrap_err(),
            store.import_bytes(raw, 1).unwrap_err(),
        ] {
            assert!(error.message.contains("Unsupported specimen feedback rule"));
        }
        assert!(!temp.path().join("recovery").exists());
        assert_eq!(store.snapshot.specimen, state);
    }
    drop(store);
    let saved = Store::open(temp.path()).unwrap().snapshot;
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.specimen, state);
}
