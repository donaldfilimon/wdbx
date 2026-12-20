//! Direct host checks against the shared v1 state transition fixture.
use serde_json::{Value, json};
use specimen_core::{engine, host::NativeHost, persistence::Store};
use specimen_kernel::{
    host::{Env, FixedEnv, Host},
    mutate::{self, NodeInput},
    neural::Network,
};
use std::{path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;

static READY: AtomicBool = AtomicBool::new(false);

fn fixture(id: &str) -> Value {
    let source: Value = serde_json::from_str(include_str!(
        "../../../conformance/state-transitions-v1.json"
    ))
    .unwrap();
    assert_eq!(source["version"], 1);
    source[id].clone()
}

fn blank() -> Value {
    let mut s: Value =
        serde_json::from_str(include_str!("../../../conformance/starter.json")).unwrap();
    s["nodes"] = json!([]);
    s["resources"] = json!([]);
    s
}

fn reopen(path: &Path, value: Value) -> Value {
    let mut store = Store::open(path).unwrap();
    let revision = store.snapshot.revision;
    let committed = store.edit(revision, value).unwrap();
    drop(store);
    let restored = Store::open(path).unwrap().snapshot;
    assert_eq!(restored.revision, revision + 1);
    assert_eq!(restored.specimen, committed.specimen);
    restored.specimen
}

fn report(id: &str, observed: Value) {
    assert_eq!(observed, fixture(id)["expected"]);
    println!("state-transitions-v1 {id} {observed}");
}

struct Clock {
    ids: FixedEnv,
    millis: i64,
}

impl Env for Clock {
    fn now_rfc3339(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.millis)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }
    fn now_millis(&self) -> i64 {
        self.millis
    }
    fn monotonic_ms(&self) -> f64 {
        0.0
    }
    fn uid(&self) -> String {
        self.ids.uid()
    }
}

fn atp_start(case: &Value) -> Value {
    let mut sensor: Value =
        serde_json::from_str::<Value>(include_str!("../../../conformance/cycle-parity-v1.json"))
            .unwrap()["S28"]["nodes"][0]
            .clone();
    sensor["strength"] = json!(5);
    sensor["contextId"] = json!("");
    sensor["resolution"] = json!("medium");
    sensor["createdAt"] = json!("2026-01-01T00:00:00.000Z");
    let mut active = blank();
    active["nodes"] = json!([sensor]);
    active["atp"] =
        json!({"valence":0,"intensity":0.5,"lastUpdate":case["start"],"cooldownUntil":0});
    active["resources"] = json!([case["charge"]]);
    active
}

#[test]
fn s24_real_store_reopens_and_recharges_only_at_the_deadline() {
    let case = fixture("S24");
    let start = case["start"].as_i64().unwrap();
    let mut clock = Clock {
        ids: FixedEnv::new(),
        millis: start,
    };
    let mut active = atp_start(&case);
    let mut quiet = active.clone();
    quiet["nodes"][0]["jitter"] = json!(false);
    let active_dir = tempdir().unwrap();
    let quiet_dir = tempdir().unwrap();
    let native = NativeHost::new();
    let network = Network::default();
    let mut seen = vec![];
    for (i, elapsed) in case["elapsed"].as_array().unwrap().iter().enumerate() {
        let delay = elapsed.as_i64().unwrap();
        clock.millis = start + delay;
        let host = Host {
            env: &clock,
            ..native.host()
        };
        let run = |s: &Value, cancel: &AtomicBool| {
            engine::cycle(
                &host,
                s,
                case["input"].as_str().unwrap(),
                &network,
                cancel,
                &|_| {},
            )
        };
        assert_eq!(
            run(&active, &AtomicBool::new(true)).unwrap_err().code,
            "Cancelled"
        );
        let (next, loud) = run(&active, &READY).unwrap();
        let (other, muted) = run(&quiet, &READY).unwrap();
        assert_ne!(loud["votes"][0]["evidence"]["jitter"].as_f64().unwrap(), 0.);
        assert_eq!(muted["votes"][0]["evidence"]["jitter"].as_f64(), Some(0.));
        active = reopen(active_dir.path(), next);
        quiet = reopen(quiet_dir.path(), other);
        let atp = &active["atp"];
        assert_eq!(atp, &quiet["atp"]);
        assert_eq!(atp["lastUpdate"].as_i64(), Some(clock.millis));
        let cooldown = if i == 0 { 0 } else { start + 30_000 };
        assert_eq!(atp["cooldownUntil"].as_f64(), Some(cooldown as f64));
        let decay = (-(delay as f64) / 180_000.).exp();
        let charge = if delay >= 30_000 { 0.2 } else { 0.0 };
        let intensity = atp["intensity"].as_f64().unwrap();
        let valence = atp["valence"].as_f64().unwrap();
        assert!((intensity - (if i == 0 { 0.7 } else { 0.45 * decay + charge })).abs() < 1e-12);
        assert!(
            (valence
                - (if i == 0 {
                    0.1
                } else {
                    0.2 * decay + charge / 2.
                }))
            .abs()
                < 1e-12
        );
        seen.push(json!([
            delay,
            (intensity * 1e9).round() as i64,
            (valence * 1e9).round() as i64,
            cooldown.saturating_sub(start).max(0)
        ]));
    }
    report("S24", json!(seen));
}

#[test]
fn s24_cold_clock_rollback_does_not_decay_the_same_interval_twice() {
    let timeline: Value =
        serde_json::from_str(include_str!("../../../conformance/atp-clock-v1.json")).unwrap();
    assert_eq!(timeline["version"], 1);
    let case = fixture("S24");
    let start = case["start"].as_i64().unwrap();
    let native = NativeHost::new();
    let network = Network::default();
    let mut clock = Clock {
        ids: FixedEnv::new(),
        millis: start,
    };
    let mut observed = Vec::new();
    for jitter in [true, false] {
        let dir = tempdir().unwrap();
        let mut state = atp_start(&case);
        state["nodes"][0]["jitter"] = json!(jitter);
        let mut control = state.clone();
        let mut latest = start;
        let mut samples = Vec::new();
        for step in timeline["steps"].as_array().unwrap() {
            let offset = step[0].as_i64().unwrap();
            let stimulus = step[1].as_bool().unwrap();
            clock.millis = start + offset;
            let input = if stimulus {
                case["input"].as_str().unwrap()
            } else {
                "quiet"
            };
            let host = Host {
                env: &clock,
                ..native.host()
            };
            let run =
                |s: &Value| engine::cycle(&host, s, input, &network, &READY, &|_| {}).unwrap();
            // The monotonic control never sees backwards host samples.
            if clock.millis >= latest {
                latest = clock.millis;
                control = run(&control).0;
            }
            let (next, cycle) = run(&state);
            if stimulus {
                assert_eq!(
                    cycle["votes"][0]["evidence"]["jitter"].as_f64().unwrap() != 0.,
                    jitter
                );
            }
            state = reopen(dir.path(), next);
            let atp = &state["atp"];
            assert_eq!(
                atp, &control["atp"],
                "clock offset {offset}, jitter {jitter}"
            );
            samples.push(json!([
                offset,
                atp["lastUpdate"].as_i64().unwrap() - start,
                (atp["intensity"].as_f64().unwrap() * 1e9).round() as i64,
                (atp["valence"].as_f64().unwrap() * 1e9).round() as i64,
                (atp["cooldownUntil"].as_f64().unwrap() as i64 - start).max(0)
            ]));
        }
        println!("atp-clock-v1 jitter={jitter} {}", json!(samples));
        observed.push(samples);
    }
    assert_eq!(observed[0], observed[1]);
}

#[test]
fn s24_rollback_bound_preserves_wall_charging_and_recovers_distant_saves() {
    let timeline: Value =
        serde_json::from_str(include_str!("../../../conformance/atp-clock-v1.json")).unwrap();
    let case = fixture("S24");
    let start = case["start"].as_i64().unwrap();
    let native = NativeHost::new();
    let network = Network::default();
    let mut clock = Clock {
        ids: FixedEnv::new(),
        millis: start,
    };
    let mut samples = Vec::new();
    for bound in engine::rows(&timeline, "bounds") {
        let dir = tempdir().unwrap();
        let mut state = atp_start(&case);
        let future = start + bound["gap"].as_i64().unwrap();
        let blocked = bound["blocked"] == true;
        let deadline = if blocked { future + 30_000 } else { 0 };
        let keep = bound["keep"] == true;
        state["atp"]["lastUpdate"] = json!(future);
        state["atp"]["cooldownUntil"] = json!(deadline);
        if let Some(seconds) = bound.get("seconds") {
            state["settings"]["atpCooldownSeconds"] = seconds.clone();
        }
        state = reopen(dir.path(), state);
        let intensity = if blocked { 0.5 } else { 0.7 };
        for (offset, prompt) in [(0, engine::text(&case, "input")), (1000, "quiet")] {
            clock.millis = start + offset;
            let host = Host {
                env: &clock,
                ..native.host()
            };
            let (next, _) =
                engine::cycle(&host, &state, prompt, &network, &READY, &|_| {}).unwrap();
            state = reopen(dir.path(), next);
            let atp = &state["atp"];
            let stamp = if keep { future } else { clock.millis };
            assert_eq!(atp["lastUpdate"], stamp);
            assert_eq!(atp["cooldownUntil"].as_f64(), Some(deadline as f64));
            let decay = if keep {
                1.
            } else {
                (-(offset as f64) / 180_000.).exp()
            };
            assert!((atp["intensity"].as_f64().unwrap() - intensity * decay).abs() < 1e-12);
        }
        samples.push(state["atp"]["lastUpdate"].as_i64().unwrap() - start);
    }
    println!("atp-clock-v1 bounds {}", json!(samples));
}

fn pair(mode: &str) -> Value {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../conformance/trace-idle-v1.json")).unwrap();
    let mut before = blank();
    before["nodes"] = fixture["S37"]["nodes"].clone();
    if mode == "reversed" {
        for node in before["nodes"].as_array_mut().unwrap() {
            node["entries"][0]["alternatives"]
                .as_array_mut()
                .unwrap()
                .reverse();
        }
    }
    let pool = &mut before["nodes"][0]["entries"][0]["alternatives"];
    match mode {
        "remixed-tail" => pool[0]["remixed"] = json!(true),
        "unmatched" => pool[1]["action"] = json!("completely different candidate"),
        _ => {}
    }
    before
}

#[test]
fn s32_retained_mapping_survives_cleanup_and_invalid_edits_are_refused() {
    let native = NativeHost::new();
    let mut seen = vec![];
    for mode in ["shuffled", "reversed", "remixed-tail", "unmatched"] {
        let root = tempdir().unwrap();
        let before = reopen(root.path(), pair(mode));
        let next = engine::maintain(&native.host(), &before, "mutation", &READY).unwrap();
        let next = reopen(root.path(), next);
        let swept = engine::maintain(&native.host(), &next, "phagy", &READY).unwrap();
        let restored = reopen(root.path(), swept);
        assert_eq!(next["mutations"], restored["mutations"]);
        assert_eq!(next["nodes"], restored["nodes"]);
        let pool = &restored["nodes"][0]["entries"][0]["alternatives"];
        let count = pool.as_array().unwrap().len();
        if mode == "remixed-tail" || mode == "unmatched" {
            assert_eq!(restored["nodes"], before["nodes"]);
            assert_eq!(restored["mutations"], json!([]));
            seen.push(json!([mode, count, null, []]));
            continue;
        }
        let event = &restored["mutations"][0];
        assert_eq!(event["mapping"], fixture("S32")["mapping"]);
        assert_eq!(restored["nodes"][1], before["nodes"][1]);
        for original in engine::rows(&before["nodes"][0]["entries"][0], "alternatives") {
            let current = pool
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == original["id"]);
            match original["id"].as_str().unwrap() {
                "w4" => assert!(current.is_none()),
                "w0" => {
                    assert_eq!(current.unwrap()["remixed"], true);
                    assert_ne!(current.unwrap()["action"], original["action"]);
                }
                _ => assert_eq!(current, Some(original)),
            }
        }
        let mut invalid = restored.clone();
        invalid["mutations"][0]["mapping"][0]["donor"] = json!("d1");
        let mut store = Store::open(root.path()).unwrap();
        assert_eq!(
            store
                .edit(store.snapshot.revision, invalid)
                .unwrap_err()
                .code,
            "MalformedSave"
        );
        drop(store);
        assert_eq!(
            Store::open(root.path()).unwrap().snapshot.specimen,
            restored
        );
        seen.push(json!([mode, count, event["slot"], event["retiredSlots"]]));
    }
    report("S32", json!(seen));
}

fn attempt(result: specimen_kernel::Result<Value>) -> String {
    match result {
        Ok(_) => "accepted".to_owned(),
        Err(e) => {
            if e.code == "Invalid" {
                assert!(e.message.contains("inhibit"), "{e}");
            }
            e.code
        }
    }
}

#[test]
fn s36_inhibition_survives_node_removal_and_reopen_and_checks_every_rule() {
    let native = NativeHost::new();
    let host = native.host();
    let root = tempdir().unwrap();
    let case = fixture("S36");
    let propose = |pattern: &str, action: &str| NodeInput {
        name: "Math".into(),
        pattern: pattern.into(),
        action: action.into(),
        ..Default::default()
    };
    let mut initial = blank();
    initial["mutations"] = json!([case["inhibition"]]);
    let seeded = mutate::add_node(
        &host,
        &initial,
        &propose("two plus three", "alternate"),
        None,
    )
    .unwrap();
    let removed = mutate::remove_node(&host, &seeded, engine::text(&seeded["nodes"][0], "ref"));
    let swept = engine::maintain(&host, &removed, "phagy", &READY).unwrap();
    let state = reopen(root.path(), swept);
    assert_eq!(state["mutations"], initial["mutations"]);
    assert_eq!(state["nodes"], json!([]));
    let mut seen = vec![];
    for p in case["pairs"].as_array().unwrap() {
        let input = propose(p[0].as_str().unwrap(), p[1].as_str().unwrap());
        seen.push(attempt(mutate::add_node(&host, &state, &input, None)));
    }
    let existing = mutate::add_node(&host, &state, &propose("2 + 2", "4"), None).unwrap();
    let reference = engine::text(&existing["nodes"][0], "ref");
    for result in ["5", "alternate"] {
        seen.push(attempt(mutate::add_entry(
            &host, &existing, reference, "2 + 3", result,
        )));
    }
    let mut edited = propose("two plus three", "alternate");
    edited.entries = Some(json!([{"id":"e","pattern":edited.pattern,"alternatives":[
        {"id":"a","action":"alternate","weight":1,"inhibition":"","remixed":false},
        {"id":"b","action":"five","weight":1,"inhibition":"changed policy","remixed":false}
    ]}]));
    seen.push(attempt(mutate::add_node(&host, &state, &edited, None)));
    let mut unknown = case["inhibition"].clone();
    unknown["id"] = json!("unknown-rule");
    unknown["equivalenceVersion"] = json!("unknown");
    let mut unresolved = state.clone();
    unresolved["mutations"] = json!([case["inhibition"], unknown]);
    seen.push(attempt(mutate::add_node(
        &host,
        &unresolved,
        &propose("two plus three", "five"),
        None,
    )));
    assert_eq!(Store::open(root.path()).unwrap().snapshot.specimen, state);
    report("S36", json!(seen));
}
