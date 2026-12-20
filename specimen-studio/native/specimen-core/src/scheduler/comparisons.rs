//! Scoped test rendezvous at the native permit boundary. Only the registered
//! synthetic cancellation token pauses work. Other tests proceed normally.
use super::*;
use crate::{engine, host::NativeHost};
use serde_json::{Value, json};
use specimen_kernel::{
    mutate::{self, NodeInput},
    neural::Network,
};
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Debug)]
enum Event {
    Waiting,
    Entered(Sender<()>),
}

static SERIAL: Mutex<()> = Mutex::new(());
const TIMEOUT: Duration = Duration::from_secs(10);
static LISTENERS: Mutex<BTreeMap<usize, Sender<Event>>> = Mutex::new(BTreeMap::new());

fn listener(token: &AtomicBool) -> Option<Sender<Event>> {
    LISTENERS
        .lock()
        .unwrap()
        .get(&std::ptr::from_ref(token).addr())
        .cloned()
}
pub(super) fn waiting(token: &AtomicBool) {
    if let Some(tx) = listener(token) {
        let _ = tx.send(Event::Waiting);
    }
}
pub(super) fn entered(token: &AtomicBool) {
    if let Some(tx) = listener(token) {
        let (release, wait) = channel();
        if tx.send(Event::Entered(release)).is_ok() {
            let _ = wait.recv_timeout(TIMEOUT);
        }
    }
}

struct Probe {
    token: Box<AtomicBool>,
    events: Receiver<Event>,
}
impl Probe {
    fn new() -> Self {
        let token = Box::new(AtomicBool::new(false));
        let (tx, events) = channel();
        LISTENERS
            .lock()
            .unwrap()
            .insert(std::ptr::from_ref(&*token).addr(), tx);
        Self { token, events }
    }
    fn next(&self) -> Event {
        self.events
            .recv_timeout(TIMEOUT)
            .expect("missing comparison")
    }
    fn hold(&self) -> Sender<()> {
        loop {
            if let Event::Entered(go) = self.next() {
                return go;
            }
        }
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        LISTENERS
            .lock()
            .unwrap()
            .remove(&std::ptr::from_ref(&*self.token).addr());
    }
}

fn build(patterns: &[&str], limit: usize) -> Value {
    let native = NativeHost::new();
    let host = native.host();
    let mut state = mutate::seed(&host);
    for key in ["nodes", "attachments", "resources"] {
        state[key] = json!([]);
    }
    state["settings"]["scanLimit"] = json!(limit);
    for (i, pattern) in patterns.iter().enumerate() {
        state = mutate::add_node(
            &host,
            &state,
            &NodeInput {
                name: format!("Target {i}"),
                pattern: (*pattern).into(),
                action: format!("Answer {i}"),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    }
    state
}
fn run(state: &Value, input: &str, cancel: &AtomicBool) -> Result<Value> {
    let (_, cycle) = engine::cycle(
        &NativeHost::new().host(),
        state,
        input,
        &Network::default(),
        cancel,
        &|_| {},
    )?;
    Ok(cycle)
}

#[test]
fn two_real_cycles_share_one_configured_comparison() {
    let _serial = SERIAL.lock().unwrap();
    let state = build(&["shore report"], 1);
    let first = Probe::new();
    let second = Probe::new();
    std::thread::scope(|threads| {
        let one = threads.spawn(|| run(&state, "shore report", &first.token));
        let release = first.hold();
        let two = threads.spawn(|| run(&state, "shore report", &second.token));
        let event = second.next();
        assert!(
            matches!(event, Event::Waiting),
            "second active at limit one: {event:?}"
        );
        release.send(()).unwrap();
        second.hold().send(()).unwrap();
        for cycle in [one, two] {
            let answer = cycle.join().unwrap().unwrap();
            assert_eq!(answer["segments"][0]["text"], "Answer 0");
        }
    });
}

#[test]
fn attachment_blocks_mutation_and_visual_until_release_and_cancel_is_scoped() {
    let _serial = SERIAL.lock().unwrap();
    let mut state = build(&["route &text", "shore report"], 1);
    state["nodes"][1]["strength"] = json!(7);
    state["attachments"] = json!([{"id":"edge","from":state["nodes"][0]["ref"],"to":state["nodes"][1]["ref"],"bidirectional":false,"hard":true,"affinity":1,"origin":"manual","evidence":0}]);
    let image = image::RgbImage::from_pixel(64, 64, image::Rgb([1u8, 2, 3]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let flag = AtomicBool::new(false);
    let analysis = crate::vision::analyze(
        bytes.get_ref(),
        crate::vision::Focus::default(),
        None,
        &flag,
    )
    .unwrap();
    let original = state.clone();
    let cycle = Probe::new();
    let idle = Probe::new();
    let visual = Probe::new();
    let cancelled = Probe::new();
    std::thread::scope(|threads| {
        let foreground = threads.spawn(|| run(&state, "route shore report", &cycle.token));
        cycle.hold().send(()).unwrap(); // initial search
        let attachment = cycle.hold(); // attached remainder
        let maintenance = threads
            .spawn(|| engine::maintain(&NativeHost::new().host(), &state, "mutation", &idle.token));
        assert!(matches!(idle.next(), Event::Waiting));
        let other = threads.spawn(|| run(&state, "shore report", &cancelled.token));
        assert!(matches!(cancelled.next(), Event::Waiting));
        let matching = threads
            .spawn(|| crate::host::compare_visual(&state, &analysis, &analysis, &visual.token));
        assert!(matches!(visual.next(), Event::Waiting));
        cancelled.token.store(true, Ordering::Relaxed);
        assert_eq!(other.join().unwrap().unwrap_err().code, "Cancelled");
        assert!(cancelled.events.try_recv().is_err());
        attachment.send(()).unwrap();
        let mutation = idle.hold();
        assert!(visual.events.try_recv().is_err());
        mutation.send(()).unwrap();
        visual.hold().send(()).unwrap();
        assert_eq!(matching.join().unwrap().unwrap()["confidence"], 100.);
        maintenance.join().unwrap().unwrap();
        let result = foreground.join().unwrap().unwrap();
        let answers = engine::rows(&result, "segments")
            .iter()
            .map(|r| engine::text(r, "text"))
            .collect::<Vec<_>>();
        assert_eq!(answers, ["Answer 0", "Answer 1"]);
    });
    assert_eq!(state, original);
    let mut malformed = analysis.clone();
    malformed.features.clear();
    assert_eq!(
        crate::host::compare_visual(&state, &analysis, &malformed, &flag)
            .unwrap_err()
            .code,
        "MalformedInput"
    );
    assert_eq!(
        run(&state, "shore report", &flag).unwrap()["segments"][0]["text"],
        "Answer 1"
    );
    println!(
        "active-scans-v1 attachment=1 waiting=3 cancelled=1 order=mutation,visual visual-error=recovered"
    );
}

#[test]
fn queued_work_survives_two_slots_and_cancellation_does_not_advance_a_chunk() {
    let _serial = SERIAL.lock().unwrap();
    let first = Probe::new();
    let blocked = Probe::new();
    let small = build(&["shore report"], 1);
    let mut state = build(&["station 0"], 2);
    state["settings"]["maxNodes"] = json!(2000);
    state["settings"]["voteThreshold"] = json!(100);
    state["settings"]["chunkSize"] = json!(256);
    let template = &state["nodes"][0];
    state["nodes"] = Value::Array(
        (0..1002)
            .map(|n| {
                let mut node = template.clone();
                node["ref"] = json!(format!("n{n}"));
                node["entries"][0]["id"] = json!(format!("e{n}"));
                node["entries"][0]["pattern"] = json!(format!("station {n}"));
                let slot = &mut node["entries"][0]["alternatives"][0];
                slot["id"] = json!(format!("a{n}"));
                slot["action"] = json!(format!("Answer {n}"));
                node
            })
            .collect(),
    );
    mutate::validate_records(&state).unwrap();
    let mut cursor = RaftCursor::new("stable", 4, 2).unwrap();
    let items = [0, 1, 2, 3];
    let advance = |c: &mut RaftCursor, cancel: &AtomicBool| {
        c.advance("stable", &items, &|v| v % 2 == 1, 1, cancel)
    };
    let ready = AtomicBool::new(false);
    assert!(!advance(&mut cursor, &ready).unwrap());
    std::thread::scope(|threads| {
        let scan = threads.spawn(|| {
            let mut covered = Vec::new();
            let progress = std::cell::RefCell::new(&mut covered);
            let (_, result) = engine::cycle(
                &NativeHost::new().host(),
                &state,
                "station 1001",
                &Network::default(),
                &first.token,
                &|step| {
                    if let Some(n) = step["checkpoint"].as_u64() {
                        progress.borrow_mut().push(n);
                    }
                },
            )
            .unwrap();
            (result, covered)
        });
        let one = first.hold();
        let two = first.hold();
        assert_eq!(COMPARISONS.0.lock().unwrap().active, 2);
        let queued = threads.spawn(|| advance(&mut cursor, &blocked.token));
        assert!(matches!(blocked.next(), Event::Waiting));
        blocked.token.store(true, Ordering::Relaxed);
        assert_eq!(queued.join().unwrap().unwrap_err().code, "Cancelled");
        let low = Probe::new();
        std::thread::scope(|jobs| {
            let job = jobs.spawn(|| run(&small, "shore report", &low.token));
            assert!(matches!(low.next(), Event::Waiting));
            two.send(()).unwrap();
            one.send(()).unwrap();
            let release = low.hold();
            assert_eq!(COMPARISONS.0.lock().unwrap().active, 1);
            release.send(()).unwrap();
            job.join().unwrap().unwrap();
        });
        for _ in 2..1002 {
            first.hold().send(()).unwrap();
        }
        let (result, covered) = scan.join().unwrap();
        assert_eq!(covered, [256, 512, 768, 1002]);
        assert_eq!(result["segments"][0]["text"], "Answer 1001");
        assert_eq!(engine::rows(&result, "votes").len(), 1);
        assert!(first.events.try_recv().is_err());
        println!(
            "active-scans-v1 peak=2 lower=1 comparisons=1002 checkpoints={covered:?} answer=1001"
        );
    });
    assert_eq!(cursor.next_index, 2);
    assert_eq!(cursor.found, [1]);
    assert!(advance(&mut cursor, &ready).unwrap());
    assert_eq!(cursor.found, [1, 3]);
}

#[test]
fn cancelled_active_work_holds_capacity_until_return_and_invalid_limits_refuse() {
    let _serial = SERIAL.lock().unwrap();
    let mut state = build(&["shore report"], 1);
    let first = Probe::new();
    let second = Probe::new();
    std::thread::scope(|threads| {
        let active = threads.spawn(|| run(&state, "shore report", &first.token));
        let release = first.hold();
        first.token.store(true, Ordering::Relaxed);
        let retry = threads.spawn(|| run(&state, "shore report", &second.token));
        assert!(matches!(second.next(), Event::Waiting));
        release.send(()).unwrap();
        assert_eq!(active.join().unwrap().unwrap_err().code, "Cancelled");
        second.hold().send(()).unwrap();
        assert_eq!(retry.join().unwrap().unwrap()["status"], "complete");
    });
    let ready = AtomicBool::new(false);
    assert_eq!(MAX_ACTIVE_SCANS, 1_000);
    for bad in [0, 1_001] {
        state["settings"]["scanLimit"] = json!(bad);
        assert_eq!(
            run(&state, "shore report", &ready).unwrap_err().code,
            "BudgetExceeded"
        );
        assert_eq!(
            comparison(bad, &ready, || panic!("invalid limit ran work"))
                .unwrap_err()
                .code,
            "BudgetExceeded"
        );
    }
    state["settings"]["scanLimit"] = json!(MAX_ACTIVE_SCANS);
    assert_eq!(
        run(&state, "shore report", &ready).unwrap()["status"],
        "complete"
    );
    println!("active-scans-v1 active-cancel=held retry=complete refused=0,1001 accepted=1000");
}
