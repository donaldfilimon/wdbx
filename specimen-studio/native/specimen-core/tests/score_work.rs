//! S18 counts comparison calls separately from the saved voting traversal.
use serde_json::{Value, json};
use specimen_core::{
    engine::{self, rows, text},
    host::NativeHost,
};
use specimen_kernel::{
    host::Host,
    mutate::{self, NodeInput},
    neural::Network,
};
use std::{cell::RefCell, sync::atomic::AtomicBool};

const FIXTURE: &str = include_str!("../../../conformance/score-work-v1.json");

fn specimen(host: &Host, case: &Value) -> Value {
    let mut state: Value =
        serde_json::from_str(include_str!("../../../conformance/starter.json")).unwrap();
    state["nodes"] = json!([]);
    state["resources"] = json!([]);
    state["attachments"] = json!([]);
    state["settings"]["voteThreshold"] = json!(case["threshold"].as_i64().unwrap_or(62));
    state["settings"]["chunkSize"] = json!(2);
    state["settings"]["jitter"] = json!(0);
    state["atp"] = json!({"valence":0,"intensity":0,"lastUpdate":0,"cooldownUntil":0});
    for (i, pattern) in rows(case, "patterns").iter().enumerate() {
        let input = NodeInput {
            name: format!("Reading {i}"),
            pattern: pattern.as_str().unwrap().into(),
            action: if case.get("size").is_some() {
                "&recall(&current_input)".into()
            } else {
                format!("Answer {i}")
            },
            ..Default::default()
        };
        state = mutate::add_node(host, &state, &input, None).unwrap();
    }
    if case["link"] == true {
        state["attachments"] = json!([{"id":"edge","from":state["nodes"][0]["ref"],"to":state["nodes"][1]["ref"],"hard":true,"bidirectional":false,"affinity":1,"origin":"manual","evidence":0}]);
    }
    if let Some(size) = case["size"].as_u64() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../conformance/trace-idle-v1.json")).unwrap();
        let batch = &fixture["S18"];
        let mut resources = rows(batch, "base")
            .iter()
            .take(size as usize)
            .cloned()
            .collect::<Vec<_>>();
        for i in resources.len()..size as usize {
            let mut row = batch["decoy"].clone();
            row["ref"] = json!(format!("d{i}"));
            row["subsystem"] = json!(if i % 2 == 1 {
                "thesaurus"
            } else {
                "chargebook"
            });
            resources.push(row);
        }
        state["resources"] = json!(resources);
    }
    state
}

fn projection(live: &[Value], cycle: &Value) -> Value {
    let saved = rows(cycle, "trace");
    let scan = live.iter().find(|s| s["phase"] == "Deep scan").unwrap();
    let work = &scan["scoringV1"];
    let prior = saved.iter().find(|s| s["phase"] == "Deep scan").unwrap();
    assert_eq!(prior["count"], scan["count"]);
    assert!(
        saved
            .iter()
            .all(|s| s.get("scoringV1").is_none() && s.get("resourceCandidates").is_none())
    );
    assert_eq!(
        live.iter().filter(|s| s.get("scoringV1").is_some()).count(),
        1
    );
    let retrieve = live.iter().find(|s| s["phase"] == "Retrieve").unwrap();
    let compose = live.iter().find(|s| s["phase"] == "Compose").unwrap();
    json!([
        retrieve["count"],
        work["searchText"],
        work["votingText"],
        work["suppliedVisual"],
        work["survivors"],
        work["attachedJobs"],
        work["negationSkips"],
        scan["count"],
        compose["resourceCandidates"],
        rows(cycle, "votes").len()
    ])
}

#[test]
fn s18_scoring_and_voting_are_distinct_on_native_worker_search() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    assert_eq!(fixture["version"], 1);
    let native = NativeHost::new();
    let host = native.host();
    let mut expected = vec![];
    let mut seen = vec![];
    for case in rows(&fixture, "cases") {
        let state = specimen(&host, case);
        let live = RefCell::new(vec![]);
        let (updated, cycle) = engine::cycle(
            &host,
            &state,
            text(case, "input"),
            &Network::default(),
            &AtomicBool::new(false),
            &|step| live.borrow_mut().push(step),
        )
        .unwrap();
        assert_eq!(
            rows(&updated, "history").last().unwrap()["trace"],
            cycle["trace"]
        );
        let result = projection(&live.into_inner(), &cycle);
        println!("score-work-v1 {} {result}", text(case, "name"));
        seen.push(result);
        expected.push(case["expected"].clone());
    }
    assert_eq!(seen, expected);
}

#[test]
fn s18_native_visual_uses_the_supplied_score_without_text_or_repeat_lookup() {
    use specimen_kernel::language::Score;
    let host = NativeHost::new();
    let state = specimen(&host.host(), &json!({"patterns":["shore report"]}));
    let entry = text(&state["nodes"][0]["entries"][0], "id").to_owned();
    let scores = std::collections::BTreeMap::from([(
        entry,
        Score {
            similarity: 95.,
            dissimilarity: 5.,
            modulation: 0.,
            jitter: 0.,
            confidence: 90.,
        },
    )]);
    let live = RefCell::new(vec![]);
    let (_, cycle) = engine::cycle_with_visual(
        &host.host(),
        &state,
        "unrelated image",
        &Network::default(),
        &AtomicBool::new(false),
        &|step| live.borrow_mut().push(step),
        Some(&scores),
    )
    .unwrap();
    let row = projection(&live.into_inner(), &cycle);
    assert_eq!(row, json!([1, 0, 0, 1, 1, 0, 0, 1, 0, 1]));
    assert_eq!(cycle["votes"][0]["base"].as_f64(), Some(90.));
    println!("native-only visual {row}");
}

#[test]
fn s18_interrupted_search_does_not_report_final_scoring() {
    let host = NativeHost::new();
    let state = specimen(
        &host.host(),
        &json!({"patterns":["station 9","station 10","station 11"]}),
    );
    let before = state.clone();
    let stop = AtomicBool::new(false);
    let err = engine::cycle(
        &host.host(),
        &state,
        "station 10",
        &Network::default(),
        &stop,
        &|step| {
            if step["covered"] == 2 {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            assert!(step.get("scoringV1").is_none());
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "Cancelled");
    assert_eq!(state, before);
}
