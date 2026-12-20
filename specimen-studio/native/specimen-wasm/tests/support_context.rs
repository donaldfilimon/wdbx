//! Run the linked-resource fixture through the native command dispatcher.
use serde_json::{Value, json};
use specimen_kernel::host::FixedHost;
use specimen_wasm::dispatch::dispatch;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

fn observe(f: &Value, case: &Value) -> Value {
    let fixed = FixedHost::default();
    let host = fixed.host();
    let run = |request: Value| dispatch(&host, &request, &|_| {}).unwrap();
    let mut state = run(json!({"op":"seed"}));
    for field in ["nodes", "attachments", "resources"] {
        state[field] = json!([]);
    }
    let mut sensor = f["sensor"].clone();
    sensor["action"] = f["actions"][case["action"].as_str().unwrap()].clone();
    state = run(json!({"op":"addNode","state":state,"input":sensor}));
    if case["peer"] == true {
        state = run(json!({"op":"addNode","state":state,"input":f["peer"]}));
        assert_ne!(state["nodes"][0]["ref"], state["nodes"][1]["ref"]);
    }
    let address = state["nodes"][0]["patternId"].clone();
    assert!(!address.as_str().unwrap().is_empty());
    let mut names = BTreeMap::new();
    for node in state["nodes"].as_array().unwrap() {
        assert_eq!(node["patternId"], address);
        names.insert(
            node["ref"].as_str().unwrap().to_owned(),
            node["name"].clone(),
        );
    }
    let mut refs = BTreeMap::new();
    for key in case["order"].as_str().unwrap().chars() {
        let term = &f["dictionary"][key.to_string()];
        let linked = key == 'w' && case["unlink"] != true;
        let link = if linked { address.clone() } else { json!("") };
        let input = json!({"subsystem":"dictionary", "text":term["text"], "value":term["value"],
            "resourceId":link,"valence":0,"intensity":0});
        state = run(json!({"op":"saveResource","state":state,"input":input}));
        let row = state["resources"].as_array().unwrap().last().unwrap();
        assert_eq!(row["resourceId"], link);
        assert_eq!(row["patternId"] == address, matches!(key, 'a' | 'd'));
        assert!(
            refs.insert(row["ref"].as_str().unwrap().to_owned(), key)
                .is_none()
        );
    }
    // Only a and d share a structural key. In particular w cannot be
    // reached by a coincidental collision with the vote key v.
    let keys = state["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["patternId"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        keys.len(),
        2 + usize::from(case["order"].as_str().unwrap().contains('v'))
    );
    let mut invalid = state["resources"][0].clone();
    invalid["resourceId"] = json!("missing");
    let error = dispatch(
        &host,
        &json!({"op":"saveResource","state":state,"input":invalid}),
        &|_| {},
    )
    .unwrap_err();
    assert_eq!(error.code, "Invalid");
    assert_eq!(error.message, "The linked ID must belong to a stored node.");
    run(json!({"op":"validate","state":state}));

    let input = case.get("input").unwrap_or(&sensor["pattern"]);
    let live = RefCell::new(Vec::new());
    let result = dispatch(
        &host,
        &json!({"op":"cycle","state":state,"input":input}),
        &|step| live.borrow_mut().push(step),
    )
    .unwrap();
    let steps = live.into_inner();
    let compose = steps
        .iter()
        .filter(|s| s["phase"] == "Compose")
        .collect::<Vec<_>>();
    assert_eq!(compose.len(), 1);
    let cycle = &result["cycle"];
    assert_eq!(
        result["state"]["history"].as_array().unwrap().last(),
        Some(cycle)
    );
    assert_eq!(result["state"]["resources"], state["resources"]);
    run(json!({"op":"validate","state":result["state"]}));
    let votes = cycle["votes"].as_array().unwrap();
    for phase in ["Retrieve", "Deep scan", "Vote"] {
        assert_eq!(
            steps.iter().find(|s| s["phase"] == phase).unwrap()["count"],
            votes.len(),
            "{phase}"
        );
    }
    let segments = cycle["segments"].as_array().unwrap();
    assert_eq!(segments.len(), votes.len().max(1));
    if votes.is_empty() {
        assert_eq!(segments[0]["text"], "That action is inhibited.");
        assert_eq!(segments[0]["sourceVotes"], json!([]));
        assert_eq!(segments[0]["contributors"], json!([]));
    }
    let mut observations = Vec::new();
    for vote in votes {
        assert_eq!(&vote["input"], input);
        let name = &names[vote["nodeRef"].as_str().unwrap()];
        let selected = vote["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| refs[id.as_str().unwrap()])
            .collect::<String>();
        let answer = segments
            .iter()
            .find(|s| s["sourceVotes"] == json!([vote["id"]]))
            .unwrap();
        assert_eq!(answer["contributors"], json!([vote["nodeRef"]]));
        observations.push(json!([name, selected, answer["text"]]));
    }
    observations.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
    json!([
        case["id"],
        cycle["status"],
        compose[0]["resourceCandidates"],
        observations
    ])
}

#[test]
fn s16_linked_support_is_distinct_from_an_emitted_lookup() {
    let f: Value =
        serde_json::from_str(include_str!("../../../conformance/support-context-v1.json")).unwrap();
    assert_eq!(f["version"], 1);
    let rows = f["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| observe(&f, case))
        .collect::<Vec<_>>();
    assert_eq!(json!(rows), f["expected"]);
    println!("support-context-v1 {}", json!(rows));
}
