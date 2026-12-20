//! Shared synthetic S16/S28 observations at the native JSON command boundary.
use serde_json::{Value, json};
use specimen_kernel::host::{Env, FixedHost};
use specimen_wasm::dispatch::reply;

fn fixture() -> Value {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../conformance/cycle-parity-v1.json")).unwrap();
    assert_eq!(fixture["version"], 1);
    assert_eq!(fixture["clock"], FixedHost::default().env.now_millis());
    fixture
}

fn starter() -> Value {
    serde_json::from_str(include_str!("../../../conformance/starter.json")).unwrap()
}

fn call(host: &FixedHost, request: &Value) -> Value {
    serde_json::from_str(&reply(&host.host(), &request.to_string(), &|_| {})).unwrap()
}

fn ok(host: &FixedHost, request: &Value) -> Value {
    let mut response = call(host, request);
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].take()
}

fn cycle(host: &FixedHost, state: &Value, input: &Value) -> Value {
    ok(host, &json!({"op":"validate", "state":state}));
    let result = ok(host, &json!({"op":"cycle", "state":state, "input":input}));
    assert_eq!(result["cycle"]["status"], "complete");
    result
}

fn s16(case: &Value) -> Vec<Value> {
    let resources = &case["resources"];
    assert_eq!(resources["a"]["patternId"], resources["d"]["patternId"]);
    assert_ne!(resources["a"]["patternId"], resources["v"]["patternId"]);
    let mut observations = vec![];
    for order in case["orders"].as_array().unwrap() {
        let mut state = starter();
        state["nodes"] = json!([case["sensor"]]);
        state["resources"] = Value::Array(
            order
                .as_str()
                .unwrap()
                .chars()
                .map(|key| resources[key.to_string()].clone())
                .collect(),
        );
        let result = cycle(&FixedHost::default(), &state, &case["input"]);
        let cycle = &result["cycle"];
        assert_eq!(cycle["votes"].as_array().unwrap().len(), 1);
        assert_eq!(cycle["segments"].as_array().unwrap().len(), 1);
        let answer = &cycle["segments"][0];
        assert!(!answer["text"].as_str().unwrap().contains("unrelated"));
        observations.push(json!([
            order,
            cycle["votes"][0]["resources"],
            answer["text"],
            answer["contributors"]
        ]));
    }
    observations
}

fn jitter(result: &Value) -> f64 {
    let cycle = &result["cycle"];
    assert_eq!(cycle["votes"].as_array().unwrap().len(), 2);
    assert_eq!(cycle["votes"][0]["nodeRef"], "peer");
    assert_eq!(cycle["votes"][1]["nodeRef"], "sensor");
    cycle["votes"][1]["evidence"]["jitter"].as_f64().unwrap()
}

fn s28(case: &Value) -> Vec<Value> {
    let mut observations = vec![];
    for trial in case["trials"].as_array().unwrap() {
        let fixed = FixedHost::default();
        let mut state = starter();
        state["nodes"] = case["nodes"].clone();
        state["resources"] = json!([]);
        state["attachments"] = json!([case["link"]]);
        state["attachments"][0]["hard"] = trial[0].clone();
        let mut initial = cycle(&fixed, &state, &case["input"]);
        assert_eq!(jitter(&initial), 0.0);
        initial["state"]["settings"]["seed"] = trial[1].clone();
        ok(&fixed, &json!({"op":"validate", "state":initial["state"]}));
        let mut request = json!({"op":"feedback", "state":initial["state"],
            "cycleId":initial["cycle"]["id"], "right":false});
        let changed = ok(&fixed, &request);
        let next = &changed["state"];
        assert_eq!(next["attachments"], state["attachments"]);
        assert_eq!(next["nodes"][1]["strength"].as_f64(), Some(4.0));
        request["state"] = next.clone();
        let repeat = call(&fixed, &request);
        assert_eq!(
            repeat["error"]["message"],
            "Feedback was already applied to this answer or segment."
        );
        let after = cycle(&fixed, next, &case["input"]);
        assert_eq!(after["state"]["attachments"], state["attachments"]);
        let strength = next["nodes"][0]["strength"].as_f64().unwrap();
        assert!(matches!(strength, 9.0 | 10.0));
        observations.push(json!([
            next["attachments"][0]["hard"],
            trial[1],
            if strength == 9.0 { 9 } else { 10 },
            jitter(&after) != 0.0,
            repeat["error"]["code"]
        ]));
    }
    observations
}

fn replay(id: &str, observe: fn(&Value) -> Vec<Value>) {
    let case = &fixture()[id];
    let rows = observe(case);
    assert_eq!(json!(rows), case["expected"]);
    assert_eq!(observe(case), rows);
    println!("cycle-parity-v1 {id} {}", json!(rows));
}

#[test]
fn s16_cycle_parity() {
    replay("S16", s16);
}

#[test]
fn s28_cycle_parity() {
    replay("S28", s28);
}
