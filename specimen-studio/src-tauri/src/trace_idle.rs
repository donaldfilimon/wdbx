//! Synthetic command-level controls using the same fixture as the WASM suite.
use super::*;
use std::process::{Command, Stdio};
use tauri::ipc::InvokeResponseBody;

#[path = "visual_support.rs"]
mod visual_support;

struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("wdbx-trace-idle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn open(&self) -> Arc<AppState> {
        Arc::new(AppState {
            store: Mutex::new(Store::open(&self.0).unwrap()),
            models: Mutex::new(
                Models::new(self.0.join("models"), self.0.join("binaries")).unwrap(),
            ),
            scheduler: Scheduler::default(),
        })
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(id: &str) -> Value {
    let data: Value =
        serde_json::from_str(include_str!("../../conformance/trace-idle-v1.json")).unwrap();
    assert_eq!(data["version"], 1);
    data[id].clone()
}

fn starter(case: &Value) -> Value {
    let mut value: Value =
        serde_json::from_str(include_str!("../../conformance/starter.json")).unwrap();
    value["nodes"] = case["nodes"].clone();
    value["resources"] = json!([]);
    value
}

fn command(app: &Arc<AppState>, request: Value) -> Result<(Value, Vec<Value>)> {
    let progress = Arc::new(Mutex::new(Vec::new()));
    let collected = progress.clone();
    let channel = Channel::new(move |body| {
        let InvokeResponseBody::Json(text) = body else {
            panic!("Expected JSON progress")
        };
        collected
            .lock()
            .unwrap()
            .push(serde_json::from_str(&text).unwrap());
        Ok(())
    });
    let value = invoke(app.clone(), request, channel)?;
    let steps = std::mem::take(&mut *progress.lock().unwrap());
    Ok((value, steps))
}

fn install(profile: &Profile, specimen: &Value) -> Arc<AppState> {
    let app = profile.open();
    let (snapshot, _) = command(
        &app,
        json!({"op":"edit", "revision":0, "specimen":specimen}),
    )
    .unwrap();
    assert_eq!(snapshot["revision"], 1);
    app
}

fn trace_for_size(case: &Value, size: usize) -> Value {
    let profile = Profile::new();
    let mut specimen = starter(case);
    specimen["atp"] = json!({"valence":0, "intensity":0, "lastUpdate":0, "cooldownUntil":0});
    let resources = (0..size)
        .map(|i| {
            case["base"].get(i).cloned().unwrap_or_else(|| {
                let mut decoy = case["decoy"].clone();
                decoy["ref"] = json!(format!("d{i}"));
                decoy["subsystem"] = json!(if i % 2 == 0 {
                    "chargebook"
                } else {
                    "thesaurus"
                });
                decoy
            })
        })
        .collect();
    specimen["resources"] = Value::Array(resources);
    let app = install(&profile, &specimen);
    let (result, live) = command(
        &app,
        json!({
            "op":"run", "revision":1, "jobId":"trace", "input":case["input"]
        }),
    )
    .unwrap();
    let reported: Vec<_> = live
        .iter()
        .filter(|s| s.get("resourceCandidates").is_some())
        .collect();
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0]["phase"], "Compose");
    let cycle = &result["cycle"];
    assert_eq!(cycle["status"], "complete");
    assert_eq!(engine::rows(cycle, "votes").len(), 1);
    let text = cycle["segments"][0]["text"].as_str().unwrap();
    assert!(!text.contains("wrong order") && !text.contains("not a hit"));
    let scans: Vec<_> = engine::rows(cycle, "trace")
        .iter()
        .filter(|s| s["phase"] == "Deep scan")
        .collect();
    assert_eq!(scans.len(), 1);
    assert!(app.scheduler.active().is_empty());
    drop(app);
    let reopened = Store::open(&profile.0).unwrap();
    assert_eq!(reopened.snapshot.revision, 2);
    let state = &reopened.snapshot.specimen;
    assert_eq!(state["history"][0]["trace"], cycle["trace"]);
    assert!(!state["history"].to_string().contains("resourceCandidates"));
    // JSON.stringify emits exact numeric zero as 0. Preserve every nonzero
    // value, so a small drift still disagrees with the shared fixture.
    let valence = state["atp"]["valence"].as_f64().unwrap();
    let valence = if valence == 0.0 {
        json!(0)
    } else {
        json!(valence)
    };
    json!([
        size,
        reported[0]["resourceCandidates"],
        scans[0]["count"],
        cycle["votes"][0]["resources"],
        valence
    ])
}

#[test]
fn s18_native_progress_and_saved_trace_are_distinct() {
    let case = fixture("S18");
    let observed = case["sizes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|size| trace_for_size(&case, usize::try_from(size.as_u64().unwrap()).unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(json!(observed), case["expected"]);
    println!("trace-idle-v1 S18 {}", json!(observed));
}

fn idle_schedule() -> Value {
    // Run the same TypeScript scheduler the desktop webview uses. The
    // subprocess supplies only synthetic timing and mode selections.
    let output = Command::new("bun")
        .args(["--no-install", "tests/idle-driver.js"])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .stdin(Stdio::null())
        .output()
        .expect("Bun is required for the Studio desktop suite");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_idle_refusals(app: &Arc<AppState>, mode: &str) {
    let before = command(app, json!({"op":"snapshot"})).unwrap().0;
    let request = |id, revision| {
        json!({
            "op":"maintenance", "jobId":id, "revision":revision, "mode":mode
        })
    };
    let held = app
        .scheduler
        .begin("first".into(), Some("maintenance".into()), 120)
        .unwrap();
    assert_eq!(command(app, request("second", 1)).unwrap_err().code, "Busy");
    drop(held);
    assert_eq!(
        command(app, request("stale", 0)).unwrap_err().code,
        "StaleRevision"
    );
    app.scheduler.cancel("cancelled");
    assert_eq!(
        command(app, request("cancelled", 1)).unwrap_err().code,
        "Cancelled"
    );
    assert!(app.scheduler.active().is_empty());
    assert_eq!(command(app, json!({"op":"snapshot"})).unwrap().0, before);
}

#[test]
fn s37_idle_schedule_drives_durable_native_commands() {
    let case = fixture("S37");
    let schedule = idle_schedule();
    assert_eq!(schedule, case["schedule"]);
    let mut state = starter(&case);
    state["settings"]["idleMin"] = case["min"].clone();
    state["settings"]["idleMax"] = case["max"].clone();
    state["settings"]["maintenance"] = json!(true);
    let profile = Profile::new();
    let mut app = install(&profile, &state);
    assert_idle_refusals(&app, "phagy");
    let mut observations = Vec::new();
    for (index, event) in schedule.as_array().unwrap().iter().enumerate() {
        let mode = &event[1];
        let (result, progress) = command(
            &app,
            json!({
                "op":"maintenance", "jobId":format!("idle-{index}"), "revision":index+1, "mode":mode
            }),
        )
        .unwrap();
        assert!(app.scheduler.active().is_empty());
        assert_eq!(
            progress.iter().any(|s| s["phase"] == "PHAGY"),
            mode == "phagy"
        );
        let snapshot = &result["snapshot"];
        assert_eq!(snapshot["revision"], index + 2);
        let next = &snapshot["specimen"];
        if mode == "phagy" {
            assert_eq!(next["nodes"], state["nodes"]);
        }
        if !engine::rows(&state, "mutations").is_empty() {
            assert_eq!(next["mutations"], state["mutations"]);
        }
        let lineage = engine::rows(next, "mutations");
        if let Some(first) = lineage.first() {
            assert_eq!(first["slot"], "w0");
            assert_eq!(first["retiredSlots"], json!(["w4"]));
        }
        let title = engine::rows(next, "events")
            .iter()
            .find(|row| row["type"] == "maintenance" || row["type"] == "mutation")
            .unwrap();
        let count = engine::rows(&next["nodes"][0]["entries"][0], "alternatives").len();
        observations.push(json!([title["title"], count, lineage.len()]));
        drop(app);
        app = profile.open();
        let reopened = command(&app, json!({"op":"snapshot"})).unwrap().0;
        assert_eq!(&reopened, snapshot);
        state = next.clone();
    }
    assert_eq!(json!(observations), case["expected"]);
    println!("trace-idle-v1 S37 {}", json!([schedule, observations]));
}

#[test]
fn s37_seeded_tag_sequence_reopens_after_every_tick() {
    let controls: Value =
        serde_json::from_str(include_str!("../../conformance/idle-sample-v1.json")).unwrap();
    assert_eq!(controls["version"], 1);
    let pair = fixture("S37");
    let schedule = idle_schedule();
    assert_eq!(schedule, pair["schedule"]);
    let mut state: Value =
        serde_json::from_str(include_str!("../../conformance/starter.json")).unwrap();
    state["settings"]["seed"] = controls["seed"].clone();
    state["settings"]["maintenance"] = json!(true);
    state["settings"]["idleMin"] = pair["min"].clone();
    state["settings"]["idleMax"] = pair["max"].clone();
    state["resources"] = json!([]);
    let nodes = state["nodes"].as_array_mut().unwrap();
    nodes.insert(0, pair["nodes"][0].clone());
    nodes.insert(8, pair["nodes"][1].clone());
    assert_eq!(nodes.len(), 10);
    let profile = Profile::new();
    let mut app = install(&profile, &state);
    assert_idle_refusals(&app, "mutation");
    let mut seen = vec![];
    let events = schedule.as_array().unwrap();
    for (i, event) in events.iter().chain(events).enumerate() {
        let mode = &event[1];
        let (result, _) = command(
            &app,
            json!({"op":"maintenance","mode":mode,"revision":i+1,"jobId":format!("seeded-{i}")}),
        )
        .unwrap();
        assert!(app.scheduler.active().is_empty());
        let expected = &result["snapshot"];
        assert_eq!(expected["revision"], i + 2);
        drop(app);
        app = profile.open();
        let (reopened, _) = command(&app, json!({"op":"snapshot"})).unwrap();
        assert_eq!(&reopened, expected);
        let next = &reopened["specimen"];
        if mode == "phagy" {
            assert_eq!(next["nodes"], state["nodes"]);
            assert_eq!(next["settings"]["seed"], state["settings"]["seed"]);
        } else {
            let lineage = engine::rows(next, "mutations");
            let remixed = engine::rows(&next["nodes"][0]["entries"][0], "alternatives")
                .iter()
                .find(|a| a["remixed"] == true)
                .map(|a| &a["action"]);
            if let Some(m) = lineage.first() {
                assert_eq!(m["recipient"], "w");
                assert_eq!(m["donor"], "d");
                assert_eq!(m["slot"], "w0");
            }
            seen.push(json!([next["settings"]["seed"], lineage.len(), remixed]));
        }
        if !engine::rows(&state, "mutations").is_empty() {
            assert_eq!(next["mutations"], state["mutations"]);
        }
        state = next.clone();
    }
    println!("s37-replay-v1 {}", json!(seen));
    assert_eq!(json!(seen), controls["expected"]);
}
