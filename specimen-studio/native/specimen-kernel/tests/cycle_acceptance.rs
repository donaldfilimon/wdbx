//! Synthetic cycle fixtures for the running text-v2 kernel, separate from
//! the experimental v3 scorer and the frozen C0 inventory.
use serde_json::{Value, json};
use specimen_kernel::{
    engine::{self, rows, text},
    host::{Env, FixedEnv, FixedHost, Host},
    language, mutate,
    neural::Network,
};
use std::sync::atomic::AtomicBool;

const PATTERN: &str = "coastal station reads early morning wind from eastern buoy 14";
const INPUT: &str = "coastal station reads early morning wind from eastern buoy 15";

fn specimen(pattern: &str, action: &str) -> Value {
    let mut state: Value =
        serde_json::from_str(include_str!("../../../conformance/starter.json")).unwrap();
    state["nodes"] = json!([{
        "ref": "sensor", "type": "pattern", "name": "Sensor",
        "patternId": language::identify(pattern).id, "jitter": true,
        "strength": 5, "tone": "neutral", "entries": [{
            "id": "report", "pattern": pattern, "alternatives": [{
                "id": "slot", "action": action, "inhibition": "", "weight": 1, "remixed": false
            }]
        }]
    }]);
    state["resources"] = json!([]);
    state
}

fn dictionary(id: &str, key: &str, value: &str) -> Value {
    json!({
        "ref":id, "text":key, "patternId":language::identify(key).id,
        "subsystem":"dictionary", "value":value, "resourceId":"",
        "valence":0, "intensity":0
    })
}

fn run(fixed: &FixedHost, state: &Value, input: &str) -> (Value, Value) {
    run_on(&fixed.host(), state, input)
}

fn run_on(host: &Host<'_>, state: &Value, input: &str) -> (Value, Value) {
    let (next, cycle) = engine::cycle(
        host,
        state,
        input,
        &Network::default(),
        &AtomicBool::new(false),
        &|_| {},
    )
    .unwrap();
    assert_eq!(cycle["status"], "complete");
    assert_eq!(rows(&cycle, "votes").len(), 1);
    (next, cycle)
}

#[test]
fn s16_activator_and_vote_retrieve_distinct_relevant_subdata() {
    let input = "shore report";
    let mut state = specimen(input, "&memory(light house) / &recall(&current_input)");
    let activator = dictionary("a", input, "calm waves");
    let vote = dictionary("v", "light house", "lamp lit");
    let decoy = dictionary("d", "report shore", "unrelated");
    // Different originals in the same bucket must be filtered after lookup.
    assert_eq!(decoy["patternId"], activator["patternId"]);
    assert_ne!(activator["patternId"], vote["patternId"]);
    for (resources, expected) in [
        (json!([decoy, activator, vote]), vec!["a", "v"]),
        (json!([vote, activator, decoy]), vec!["a", "v"]),
        (json!([decoy, activator]), vec!["a"]),
        (json!([vote, decoy]), vec!["v"]),
        (json!([decoy]), vec![]),
    ] {
        state["resources"] = resources;
        let (_, cycle) = run(&FixedHost::default(), &state, input);
        let mut refs = cycle["votes"][0]["resources"].as_array().unwrap().clone();
        refs.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        assert_eq!(refs, json!(expected).as_array().unwrap().as_slice());
        let reply = text(&cycle["segments"][0], "text");
        assert_eq!(reply.contains("calm waves"), expected.contains(&"a"));
        assert_eq!(reply.starts_with("lamp lit"), expected.contains(&"v"));
        assert_eq!(
            reply.starts_with("No matching supporting resource."),
            !expected.contains(&"v")
        );
        assert!(!reply.contains("unrelated"));
        assert_eq!(cycle["segments"][0]["contributors"], json!(["sensor"]));
    }
}

fn charged(fixed: &FixedHost) -> Value {
    let mut state = specimen(PATTERN, "weather");
    state["atp"] = json!({"valence":0.0,"intensity":0.5,"lastUpdate":fixed.env.now_millis(),"cooldownUntil":0});
    state["resources"] = json!([{
        "ref":"wind", "text":"wind", "subsystem":"chargebook",
        "value":"gust", "valence":0.5, "intensity":1.0, "resourceId":""
    }]);
    // Numeric literals share a bucket, but the comparison is not an endpoint.
    assert_eq!(language::identify(PATTERN).id, language::identify(INPUT).id);
    assert!((62.0..99.0).contains(&language::score(PATTERN, INPUT).confidence));
    state
}

#[test]
fn s24_buildup_release_and_cooldown_survive_json_roundtrip_without_jitter_drift() {
    let fixed = FixedHost::default();
    let mut active = charged(&fixed);
    let mut control = active.clone();
    control["nodes"][0]["jitter"] = json!(false);
    for (intensity, valence, cooldown) in [(0.7, 0.1, 0), (0.45, 0.2, 30_000), (0.45, 0.2, 30_000)]
    {
        let (next, cycle) = run(&fixed, &active, INPUT);
        let (reference, quiet) = run(&fixed, &control, INPUT);
        assert_ne!(cycle["votes"][0]["evidence"]["jitter"], 0.0);
        assert_eq!(quiet["votes"][0]["evidence"]["jitter"], 0.0);
        let atp = &next["atp"];
        assert_eq!(atp, &reference["atp"]);
        assert!((atp["intensity"].as_f64().unwrap() - intensity).abs() < 1e-12);
        assert!((atp["valence"].as_f64().unwrap() - valence).abs() < 1e-12);
        let until = if cooldown == 0 {
            0
        } else {
            fixed.env.now_millis() + cooldown
        };
        assert_eq!(atp["cooldownUntil"].as_f64(), Some(until as f64));
        active = serde_json::from_slice(&serde_json::to_vec(&next).unwrap()).unwrap();
        control = reference;
    }
    // The active and quiet snapshots were serialized at the instant of
    // release. Advance the host clock to either side of the cooldown edge.
    struct Clock<'a>(&'a FixedEnv, i64);
    impl Env for Clock<'_> {
        fn now_rfc3339(&self) -> String {
            if self.1 == 29_999 {
                "2026-01-01T00:00:29.999Z".into()
            } else {
                "2026-01-01T00:00:30.000Z".into()
            }
        }
        fn now_millis(&self) -> i64 {
            self.0.now_millis() + self.1
        }
        fn uid(&self) -> String {
            self.0.uid()
        }
        fn monotonic_ms(&self) -> f64 {
            self.1 as f64
        }
    }
    for (elapsed, delta) in [(29_999, 0.0), (30_000, 0.2)] {
        let clock = Clock(&fixed.env, elapsed);
        let host = Host {
            env: &clock,
            ..fixed.host()
        };
        let (next, _) = run_on(&host, &active, INPUT);
        let (quiet, _) = run_on(&host, &control, INPUT);
        let decay = (-(elapsed as f64) / 180_000.).exp();
        assert_eq!(next["atp"], quiet["atp"]);
        assert!(
            (next["atp"]["intensity"].as_f64().unwrap() - (0.45 * decay + delta)).abs() < 1e-12
        );
        assert!(
            (next["atp"]["valence"].as_f64().unwrap() - (0.2 * decay + delta / 2.)).abs() < 1e-12
        );
    }
}

#[test]
fn s28_losing_maximum_strength_restores_jitter_without_changing_attachment_mode() {
    let fixed = FixedHost::default();
    for hard in [true, false] {
        let mut state = charged(&fixed);
        state["nodes"][0]["strength"] = state["settings"]["maxStrength"].clone();
        let mut peer = state["nodes"][0].clone();
        peer["ref"] = json!("peer");
        peer["entries"][0]["id"] = json!("other");
        peer["entries"][0]["alternatives"][0]["id"] = json!("other-slot");
        peer["entries"][0]["pattern"] = json!("barnacle");
        peer["patternId"] = json!(language::identify("barnacle").id);
        state["nodes"].as_array_mut().unwrap().push(peer);
        state["attachments"] =
            json!([{"id":"link","from":"sensor","to":"peer","hard":hard,"affinity":0.5}]);
        let (mut first, cycle) = run(&fixed, &state, INPUT);
        assert_eq!(cycle["votes"][0]["evidence"]["jitter"], 0.0);
        for (seed, expected) in [(1u64, 9.0), (1u64 << 33, 10.0)] {
            first["settings"]["seed"] = json!(seed);
            let (changed, _) =
                mutate::feedback(&fixed.host(), &first, text(&cycle, "id"), false, None).unwrap();
            assert_eq!(changed["nodes"][0]["strength"].as_f64(), Some(expected));
            assert_eq!(changed["attachments"], state["attachments"]);
            let (next, after) = run(&fixed, &changed, INPUT);
            assert_eq!(
                after["votes"][0]["evidence"]["jitter"] == 0.0,
                expected == 10.0
            );
            assert_eq!(next["attachments"], state["attachments"]);
        }
    }
}

#[test]
fn s18_side_lookups_only_visit_key_hits_and_matching_phrases() {
    let input = "shore report";
    let mut state = specimen(input, "&recall(&current_input)");
    let mut charge = dictionary("charge", "hor", "gale");
    charge["subsystem"] = json!("chargebook");
    charge["valence"] = json!(0.5);
    let mut alias = dictionary("alias", "por", "abc");
    alias["subsystem"] = json!("thesaurus");
    let standard = vec![
        dictionary("a", input, "a calm day"),
        dictionary("collision", "report shore", "wrong order"),
        charge,
        alias,
    ];
    for (size, hits, expected) in [
        (0, 0, json!([])),
        (4, 6, json!(["a"])),
        (1024, 6, json!(["a"])),
    ] {
        let mut resources = if size == 0 { vec![] } else { standard.clone() };
        let decoy = dictionary("d", "not an indexed hit", "unrelated");
        for i in resources.len()..size {
            let mut decoy = decoy.clone();
            decoy["ref"] = json!(format!("d{i}"));
            decoy["subsystem"] = json!(if i % 2 == 0 {
                "chargebook"
            } else {
                "thesaurus"
            });
            decoy["valence"] = json!(-1.);
            resources.push(decoy);
        }
        state["resources"] = Value::Array(resources);
        state["atp"] = json!({"valence":0.0,"intensity":0.0,"lastUpdate":0,"cooldownUntil":0});
        let visits = std::cell::Cell::new(None);
        let (next, cycle) = engine::cycle(
            &FixedHost::default().host(),
            &state,
            input,
            &Network::default(),
            &AtomicBool::new(false),
            &|step| {
                if step["phase"] == "Compose" {
                    visits.set(step["resourceCandidates"].as_u64());
                }
            },
        )
        .unwrap();
        assert_eq!(cycle["status"], "complete");
        assert_eq!(cycle["votes"][0]["resources"], expected);
        assert_eq!(next["atp"]["valence"], if size == 0 { 0.0 } else { 0.1 });
        let count = |phase: &str| {
            rows(&cycle, "trace")
                .iter()
                .find(|step| step["phase"] == phase)
                .and_then(|step| step["count"].as_u64())
        };
        assert_eq!(count("Deep scan"), Some(1));
        // Two same-key candidates per support lookup, plus one matching
        // substring in each side organ. Only one original passes relevance.
        assert_eq!(visits.get(), Some(hits));
        assert!(
            rows(&cycle, "trace")
                .iter()
                .all(|s| s.get("resourceCandidates").is_none())
        );
    }
}
