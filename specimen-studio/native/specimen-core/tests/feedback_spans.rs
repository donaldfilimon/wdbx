//! S27. Use the actual segment map, including the same voter in other colors.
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

fn apply(host: &Host<'_>, state: &Value, line: &str) -> specimen_core::Result<Applied> {
    let Parsed::Command { command } = command::parse(line)? else {
        panic!("expected command");
    };
    command::apply(host, state, None, *command)
}

fn node<'a>(state: &'a Value, name: &str) -> &'a Value {
    rows(state, "nodes")
        .iter()
        .find(|n| n["name"] == name)
        .unwrap()
}

fn strengths(state: &Value) -> [u64; 3] {
    ["Calculate", "Greeting", "Repeat"].map(|name| {
        let strength = node(state, name)["strength"].as_f64().unwrap();
        assert_eq!(strength.fract(), 0.);
        strength as u64
    })
}

fn provenance(state: &Value, layout: &str) -> (String, String) {
    let history = rows(state, "history");
    assert_eq!(history.len(), 1);
    let segments = rows(&history[0], "segments");
    let colors = ["green", "violet", "amber", "blue", "rose", "cyan"];
    assert_eq!(segments.len(), 1 + (layout.len() - 1) * colors.len());
    let names = ["Calculate", "Greeting", "Repeat"];
    let ids = names.map(|name| text(node(state, name), "ref"));
    assert!(ids.iter().all(|id| !id.is_empty()));
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    let mut green = String::new();
    let mut order = String::new();
    let mut seen = Vec::new();
    for (i, part) in segments.iter().enumerate() {
        assert_eq!(part["color"], colors[i % colors.len()]);
        let [id] = rows(part, "contributors") else {
            panic!("expected exactly one voting node per segment");
        };
        match text(part, "color") {
            "green" => {
                let symbol = if id == ids[0] {
                    'C'
                } else {
                    assert_eq!(id, ids[1]);
                    'G'
                };
                green.push(symbol);
                if !seen.contains(&id) {
                    order.push(symbol);
                    seen.push(id);
                }
            }
            "violet" => assert_eq!(id, ids[2]),
            _ => assert_eq!(id, ids[0]),
        }
    }
    assert_eq!(green, layout);
    (green, order)
}

fn trial(
    host: &Host<'_>,
    version: &str,
    layout: &str,
    state: &Value,
    draw: &Value,
    fixture: &Value,
) -> Value {
    let (green, order) = provenance(state, layout);
    let mut before = state.clone();
    before["settings"]["seed"] = draw["seed"].clone();
    engine::validate(&before).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    store.edit(0, before.clone()).unwrap();
    let applied = apply(host, &store.snapshot.specimen, "/right green").unwrap();
    let next = &applied.state;
    let mut expected = before.clone();
    let mut hits = 0;
    for (i, letter) in order.chars().enumerate() {
        let name = if letter == 'C' {
            "Calculate"
        } else {
            "Greeting"
        };
        if draw[version][i] == 1 {
            hits += 1;
            let voter = expected["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|n| n["name"] == name)
                .unwrap();
            voter["strength"] = json!(voter["strength"].as_f64().unwrap() + 1.);
        } else {
            assert_eq!(draw[version][i], 0);
        }
    }
    // Match every node byte. The seed assertion below also catches a draw
    // that changed no strengths.
    assert_eq!(
        serde_json::to_vec(&next["nodes"]).unwrap(),
        serde_json::to_vec(&expected["nodes"]).unwrap()
    );
    let count = order.len();
    let message =
        format!("{hits} of {count} contributors changed strength after independent coin flips.");
    assert_eq!(applied.message, message);
    let event = &next["events"][0];
    assert_eq!(event["type"], "feedback");
    assert_eq!(event["title"], "Positive feedback");
    assert_eq!(event["detail"], message);
    assert!(!text(event, "id").is_empty());
    expected["events"]
        .as_array_mut()
        .unwrap()
        .insert(0, event.clone());
    expected["updatedAt"] = next["updatedAt"].clone();
    expected["history"][0]["feedback"] = json!(["green"]);
    expected["settings"]["seed"] = draw[if count == 1 { "once" } else { "twice" }].clone();
    assert_eq!(next, &expected);
    let committed = store.edit(1, next.clone()).unwrap();
    assert_eq!(committed.revision, 2);
    drop(store);
    let reopened = Store::open(temp.path()).unwrap();
    assert_eq!(json!(reopened.snapshot), json!(committed));
    let saved = &reopened.snapshot.specimen;
    assert_eq!(saved, next);
    let mut retries = Vec::new();
    for (i, line) in rows(fixture, "retries").iter().enumerate() {
        let err = apply(host, saved, line.as_str().unwrap()).unwrap_err();
        assert_eq!(err.code, "Invalid");
        assert!(err.message.contains(if i == 0 {
            "already applied"
        } else {
            "already received"
        }));
        retries.push(err.code);
    }
    drop(reopened);
    assert_eq!(
        json!(Store::open(temp.path()).unwrap().snapshot),
        json!(committed)
    );
    json!({
        "version": version, "layout": layout, "seed": before["settings"]["seed"],
        "spans": rows(&next["history"][0], "segments").len(), "green": green, "order": order,
        "from": strengths(&before), "to": strengths(next), "next": next["settings"]["seed"],
        "message": applied.message, "event": event["type"],
        "feedback": next["history"][0]["feedback"], "retries": retries,
    })
}

#[test]
fn green_repetition_uses_one_draw_per_distinct_voter_across_reopen() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../conformance/feedback-spans-v1.json")).unwrap();
    let draws: Value =
        serde_json::from_str(include_str!("../../../conformance/feedback-draw-v2.json")).unwrap();
    let native = NativeHost::new();
    let host = native.host();
    let legacy = adapt_import(
        &host,
        include_str!("../../../conformance/starter.json"),
        "starter.json",
    )
    .unwrap()
    .specimen;
    assert!(legacy.get("feedbackRule").is_none());
    let current = mutate::seed(&host);
    assert_eq!(current["feedbackRule"], draws["rule"]);
    let mut results = Vec::new();
    for (version, mut source) in [("legacy", legacy), ("current", current)] {
        source["settings"]["fanoutLimit"] = fixture["fanoutLimit"].clone();
        mutate::validate_settings(&source["settings"]).unwrap();
        for layout in rows(&fixture, "layouts") {
            let layout = layout.as_str().unwrap();
            let input = layout
                .chars()
                .map(|symbol| fixture["phrases"][symbol.to_string()].as_str().unwrap())
                .collect::<Vec<_>>()
                .join(text(&fixture, "join"));
            let (state, cycle) = engine::cycle(
                &host,
                &source,
                &input,
                &Network::default(),
                &AtomicBool::new(false),
                &|_| {},
            )
            .unwrap();
            assert_eq!(state["history"][0], cycle);
            assert_eq!(cycle["feedback"], json!([]));
            for seed in rows(&fixture, "seeds") {
                let draw = rows(&draws, "cases")
                    .iter()
                    .find(|r| r["seed"] == *seed)
                    .unwrap();
                results.push(trial(&host, version, layout, &state, draw, &fixture));
            }
        }
    }
    assert_eq!(results.len(), 80);
    println!("\ns27-host native\ns27-v1 {}", json!(results));
}
