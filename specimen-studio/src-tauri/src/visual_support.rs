//! Exercise the native command boundary with synthetic imagery and a private Store.
use super::*;
use specimen_core::neural::{self, Network};
use std::io::Write;

fn wasm_client(profile: &Profile, request: Value) -> Value {
    let mut child = Command::new("bun")
        .args(["--no-install", "tests/visual-support.mjs", "--profile"])
        .arg(&profile.0)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Bun is required for the Studio desktop suite");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn call(app: &Arc<AppState>, mut request: Value) -> Value {
    request["revision"] = json!(app.store.lock().unwrap().snapshot.revision);
    request["jobId"] = json!(specimen_core::uid());
    command(app, request).unwrap().0
}

fn learn(app: &Arc<AppState>, name: &str, bytes: &Value) -> Value {
    let image = call(app, json!({"op":"analyze", "bytes":bytes}));
    let snapshot = call(
        app,
        json!({
            "op":"learnVisual", "name":name, "asset":image["asset"], "analysis":image["analysis"],
        }),
    );
    let resource = engine::rows(&snapshot["specimen"], "resources")
        .last()
        .unwrap()
        .clone();
    assert_eq!(resource["subsystem"], "imaginarium");
    assert_eq!(resource["asset"], image["asset"]);
    assert_eq!(resource["visualFeatures"], image["analysis"]["features"]);
    assert_eq!(engine::rows(&resource, "visualFeatures").len(), 80);
    resource
}

fn find<'a>(state: &'a Value, id: &Value) -> &'a Value {
    engine::rows(state, "nodes")
        .iter()
        .find(|n| n["ref"] == *id)
        .unwrap()
}

#[test]
fn s16_visual_support_is_not_a_text_voter() {
    let profile = Profile::new();
    let inputs = wasm_client(&profile, json!({"start":true}));
    let app = install(&profile, &inputs["starter"]);
    let image = learn(&app, "hello", &inputs["red"]);
    let result = call(&app, json!({"op":"run","input":"hello"}));
    let cycle = &result["cycle"];
    let [vote] = engine::rows(cycle, "votes") else {
        panic!("expected Greeting only")
    };
    let [part] = engine::rows(cycle, "segments") else {
        panic!("expected one segment")
    };
    let id = &image["nodeRef"];
    let mut before = result["snapshot"]["specimen"].clone();
    assert_eq!(find(&before, &vote["nodeRef"])["name"], "Greeting");
    assert_ne!(*id, vote["nodeRef"]);
    assert!(engine::rows(vote, "resources").contains(&image["ref"]));
    assert_eq!(part["sourceVotes"], json!([vote["id"]]));
    before["settings"]["seed"] = json!(1);
    call(&app, json!({"op":"edit", "specimen":before}));
    let applied = wasm_client(&profile, json!({"specimen":before}));
    let saved = call(&app, json!({"op":"edit","specimen":applied["state"]}));
    drop(app);
    let app = profile.open();
    let cold = call(&app, json!({"op":"snapshot"}));
    assert_eq!(cold, saved);
    let after = &cold["specimen"];
    println!(
        "S16 support only: one Greeting vote, {} contributor(s), image strength {} -> {}, seed 1 -> {}, {}",
        engine::rows(part, "contributors").len(),
        find(&before, id)["strength"],
        find(after, id)["strength"],
        after["settings"]["seed"],
        applied["message"]
    );
    assert_eq!(
        find(after, id)["strength"],
        find(&before, id)["strength"],
        "retrieved image had no vote"
    );
    assert_eq!(part["contributors"], json!([vote["nodeRef"]]));
    assert_eq!(after["settings"]["seed"], 1082269761);
    assert_eq!(find(after, &vote["nodeRef"])["strength"].as_f64(), Some(6.));

    // Matching the same image through native visual analysis emits a real vote.
    let recognition = call(
        &app,
        json!({
            "op":"runVisual", "asset":image["asset"], "focus":Focus::default(),
        }),
    );
    let recognized = &recognition["cycle"];
    let [visual_vote] = engine::rows(recognized, "votes") else {
        panic!("expected one real visual vote")
    };
    assert_eq!(visual_vote["nodeRef"], *id);
    let part = &recognized["segments"][0];
    assert_eq!(part["sourceVotes"], json!([visual_vote["id"]]));
    assert_eq!(part["contributors"], json!([id]));
    let mut state = recognition["snapshot"]["specimen"].clone();
    state["settings"]["seed"] = json!(1);
    let applied = wasm_client(&profile, json!({"specimen":state}));
    let saved = call(&app, json!({"op":"edit","specimen":applied["state"]}));
    assert_eq!(find(&saved["specimen"], id)["strength"].as_f64(), Some(6.));
    assert_eq!(
        find(&saved["specimen"], &vote["nodeRef"]),
        find(after, &vote["nodeRef"])
    );
    assert_eq!(saved["specimen"]["settings"]["seed"], 1082269761);
    drop(app);
    assert_eq!(call(&profile.open(), json!({"op":"snapshot"})), saved);
    println!(
        "S16 genuine visual: one image vote, image strength 5 -> 6, Greeting unchanged after reopen"
    );
}

const PROMPT: &str = "imagine ruby cobalt";

fn outputs(cycle: &Value) -> [u32; 32] {
    let brightness = engine::rows(&cycle["visual"], "brightnessArray");
    assert_eq!(brightness.len(), 32);
    std::array::from_fn(|i| (brightness[i].as_f64().unwrap() as f32).to_bits())
}

// Compute the visual contribution from the known RGB pixels, independently
// of the resource feature vectors. Use the same text encoder and CPU decoder.
fn expected(before: &Value, ingredients: &[&Value], omit: Option<usize>) -> [u32; 32] {
    let specimen = &before["specimen"];
    let labels = ingredients
        .iter()
        .map(|r| engine::text(r, "value").to_owned())
        .collect::<Vec<_>>();
    let mut features = neural::encode(
        PROMPT,
        &labels,
        specimen["atp"]["valence"].as_f64().unwrap() as f32,
        specimen["atp"]["intensity"].as_f64().unwrap() as f32,
    );
    let visuals: Vec<_> = ingredients
        .iter()
        .filter(|r| r["subsystem"] == "imaginarium")
        .collect();
    for (i, resource) in visuals.iter().enumerate() {
        // A uniform pixel puts the full histogram in one of 64 RGB bins.
        // The sixteen foreground cells are zero. Each image has equal weight.
        let bin = match engine::text(resource, "text") {
            "ruby" => 48,
            "cobalt" => 3,
            other => panic!("unexpected image {other}"),
        };
        let mut histogram = vec![0.; 80];
        histogram[bin] = 1.;
        assert_eq!(resource["visualFeatures"], json!(histogram));
        if Some(i) != omit {
            features[bin] = (features[bin] + 1. / visuals.len() as f32).min(1.);
        }
    }
    let network: Network = serde_json::from_value(before["network"].clone()).unwrap();
    let seed = specimen["settings"]["seed"].as_u64().unwrap();
    let synthesis = network
        .run(&features, !ingredients.is_empty(), seed, None)
        .unwrap();
    std::array::from_fn(|i| synthesis.values[i].clamp(0., 1.).to_bits())
}

fn check_contents(before: &Value, after: &Value) {
    for key in ["network", "visuals", "artifacts", "tombstones", "nativeIds"] {
        assert!(
            serde_json::to_vec(&before[key]).unwrap() == serde_json::to_vec(&after[key]).unwrap(),
            "changed {key}"
        );
    }
    for key in [
        "nodes",
        "resources",
        "attachments",
        "mutations",
        "proposals",
    ] {
        assert_eq!(
            before["specimen"][key], after["specimen"][key],
            "changed {key}"
        );
    }
}

fn imagine(profile: &Profile, app: &Arc<AppState>, supports: &[Value]) -> [u32; 32] {
    let before = call(app, json!({"op":"snapshot"}));
    let output = call(app, json!({"op":"run", "input":PROMPT}));
    check_contents(&before, &output["snapshot"]);
    let cycle = &output["cycle"];
    let [vote] = engine::rows(cycle, "votes") else {
        panic!("expected only Imagine")
    };
    let voter = &vote["nodeRef"];
    assert_eq!(find(&before["specimen"], voter)["name"], "Imagine");
    let resources = engine::rows(vote, "resources");
    // The starter also retrieves the action's sigil metadata. It contributes
    // to the text encoding but must not dilute the visual denominator.
    let sigil = engine::rows(&before["specimen"], "resources")
        .iter()
        .find(|r| r["subsystem"] == "sigils" && r["text"] == "&current_input")
        .unwrap();
    assert!(resources.contains(&sigil["ref"]));
    assert_eq!(resources.len(), supports.len() + 1);
    let ordered = resources
        .iter()
        .map(|id| {
            supports
                .iter()
                .chain([sigil])
                .find(|r| r["ref"] == *id)
                .expect("unrequested ingredient")
        })
        .collect::<Vec<_>>();
    assert!(supports.iter().all(|r| resources.contains(&r["ref"])));
    let wasm = wasm_client(
        profile,
        json!({
            "input":PROMPT,"specimen":before["specimen"],"network":before["network"],
        }),
    );
    let actual = outputs(cycle);
    for answer in [cycle, &wasm] {
        let [source] = engine::rows(answer, "votes") else {
            panic!("unexpected voter count")
        };
        assert_eq!(source["nodeRef"], *voter);
        assert_eq!(source["resources"], vote["resources"]);
        assert_eq!(answer["segments"][0]["sourceVotes"], json!([source["id"]]));
        assert_eq!(answer["segments"][0]["contributors"], json!([voter]));
        assert_eq!(answer["visual"]["synthesis"]["backend"], "cpu");
        assert_eq!(outputs(answer), actual);
    }
    assert_eq!(actual, expected(&before, &ordered, None));
    for i in 0..supports.len() {
        // Keep support labels, count, denominator and seed constant so a
        // text-only change cannot explain the observed difference.
        assert_ne!(
            actual,
            expected(&before, &ordered, Some(i)),
            "visual {i} had no effect"
        );
    }
    actual
}

#[test]
fn s22_image_pool_is_transient_before_and_after_cold_reopen() {
    let inputs = wasm_client(&Profile::new(), json!({"start":true}));
    let mut baselines = Vec::new();
    for names in [
        &[][..],
        &["orchid"],
        &["ruby"],
        &["cobalt"],
        &["ruby", "cobalt"],
        &["cobalt", "ruby"],
    ] {
        let profile = Profile::new();
        let app = install(&profile, &inputs["starter"]);
        let mut supports = Vec::new();
        for &name in names {
            let bytes = if name == "cobalt" {
                &inputs["blue"]
            } else {
                &inputs["red"]
            };
            let resource = learn(&app, name, bytes);
            if name != "orchid" {
                supports.push(resource);
            }
        }
        let initial = call(&app, json!({"op":"snapshot"}));
        let values = imagine(&profile, &app, &supports);
        let committed = call(&app, json!({"op":"snapshot"}));
        drop(app);
        let app = profile.open();
        assert_eq!(call(&app, json!({"op":"snapshot"})), committed);
        imagine(&profile, &app, &supports);
        drop(app);
        let final_state = call(&profile.open(), json!({"op":"snapshot"}));
        check_contents(&initial, &final_state);
        assert_eq!(engine::rows(&final_state["specimen"], "history").len(), 2);
        println!(
            "S22 {names:?} selected={} 32/32 native + WASM twice, stored weights unchanged, first f32 bits {values:?}",
            supports.len()
        );
        baselines.push(values);
    }
    assert_eq!(
        baselines[0], baselines[1],
        "unrelated image entered the pool"
    );
    assert_ne!(baselines[2], baselines[3]);
    assert_ne!(baselines[4], baselines[2]);
    assert_ne!(baselines[4], baselines[3]);
    assert_eq!(
        baselines[4], baselines[5],
        "insertion order changed the pool"
    );
}

#[test]
fn truncated_visual_analysis_is_refused_before_learning() {
    let profile = Profile::new();
    let inputs = wasm_client(&profile, json!({"start":true}));
    let app = install(&profile, &inputs["starter"]);
    let mut image = call(&app, json!({"op":"analyze","bytes":inputs["red"]}));
    image["analysis"]["features"].as_array_mut().unwrap().pop();
    let before = call(&app, json!({"op":"snapshot"}));
    let err = command(
        &app,
        json!({"op":"learnVisual","revision":before["revision"],"name":"ruby",
        "asset":image["asset"],"analysis":image["analysis"]}),
    )
    .unwrap_err();
    assert_eq!(err.code, "MalformedSave");
    drop(app);
    assert_eq!(call(&profile.open(), json!({"op":"snapshot"})), before);
}
