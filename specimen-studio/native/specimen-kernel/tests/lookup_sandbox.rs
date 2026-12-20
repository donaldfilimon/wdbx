//! Frozen, synthetic lookup workloads. Clock values are injected to check
//! decisions deterministically; they are not performance measurements.
use specimen_kernel::{
    Result,
    host::{Env, Host},
    identity::*,
    language::Expr,
    search::{Search, Sequential},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn key(k: u8) -> PatternKey {
    PatternKey::new("fixture", "text", "low", [k; 32])
}
fn population() -> Population {
    Population::new("tenant", "specimen", "pattern")
}
fn table(count: u128) -> HybridTable {
    let mut table = HybridTable::default();
    for i in 1..=count {
        let text = vec![Expr::Text {
            value: "literal".into(),
        }];
        let entry = EntryRecord {
            population: population(),
            node: NodeRef(i),
            reference: EntryRef(10_000 + i),
            key: key(if i % 3 == 0 { 1 } else { 0 }),
            original: format!("case {i}"),
            ast: ActionAst {
                bind: text.clone(),
                alternatives: vec![Alternative {
                    action: text,
                    inhibited: false,
                    weight: 1.,
                }],
            },
            resource: None,
        };
        table.insert(entry, None).unwrap();
    }
    table
}

struct Timings {
    durations: [f64; 9],
    reads: AtomicUsize,
    calls: AtomicUsize,
    lose_hit: bool,
}
impl Timings {
    fn new(durations: [f64; 9]) -> Self {
        Self {
            durations,
            reads: AtomicUsize::default(),
            calls: AtomicUsize::default(),
            lose_hit: false,
        }
    }
    fn host(&self) -> Host<'_> {
        Host {
            env: self,
            search: self,
            accel: None,
        }
    }
}
impl Env for Timings {
    fn now_rfc3339(&self) -> String {
        unreachable!()
    }
    fn now_millis(&self) -> i64 {
        unreachable!()
    }
    fn uid(&self) -> String {
        unreachable!()
    }
    fn monotonic_ms(&self) -> f64 {
        let i = self.reads.fetch_add(1, Ordering::Relaxed);
        self.durations[..i.div_ceil(2)].iter().sum()
    }
}
impl Search for Timings {
    fn find_all(
        &self,
        len: usize,
        predicate: &(dyn Fn(usize) -> bool + Sync),
        chunk: usize,
        workers: usize,
        cancel: &AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Vec<usize>> {
        assert_eq!((chunk, workers), (7, 3));
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut hits = Sequential.find_all(len, predicate, chunk, workers, cancel, progress)?;
        if self.lose_hit {
            hits.pop();
        }
        Ok(hits)
    }
}
const LIMITS: LookupLimits = LookupLimits {
    chunk: 7,
    workers: 3,
};

#[test]
fn s41_loop_wins_near_tie_without_raft_dispatch_and_at_five_percent_index_wins() {
    let table = table(77);
    let population = population();
    let cancel = AtomicBool::new(false);
    for (time, winner) in [(104., LookupMethod::Loop), (105., LookupMethod::Index)] {
        let clock = Timings::new([time, 100., 200., time, 100., 200., 1000., 100., 200.]);
        let tuned = table
            .sandbox(
                &population,
                &[key(0), key(1), key(7)],
                &clock.host(),
                LIMITS,
                &cancel,
            )
            .unwrap();
        assert_eq!(tuned.method(), winner);
        let trials = clock.calls.load(Ordering::Relaxed);
        assert_eq!(trials, 9);
        for i in [0, 1, 7] {
            assert_eq!(
                tuned.find_all(&key(i), &cancel).unwrap(),
                table.find_all(&population, &key(i))
            );
        }
        assert_eq!(clock.calls.load(Ordering::Relaxed), trials);
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            tuned.find_all(&key(0), &cancel).unwrap_err().code,
            "Cancelled"
        );
        cancel.store(false, Ordering::Relaxed);
    }
}

#[test]
fn s41_incomplete_but_faster_rafts_are_disqualified() {
    let table = table(65);
    let population = population();
    let cancel = AtomicBool::new(false);
    for lose_hit in [false, true] {
        let mut clock = Timings::new([12., 15., 1., 12., 15., 1., 12., 15., 1.]);
        clock.lose_hit = lose_hit;
        let tuned = table
            .sandbox(
                &population,
                &[key(0), key(1)],
                &clock.host(),
                LIMITS,
                &cancel,
            )
            .unwrap();
        assert_eq!(
            tuned.method(),
            if lose_hit {
                LookupMethod::Loop
            } else {
                LookupMethod::Rafts
            }
        );
        let trials = clock.calls.load(Ordering::Relaxed);
        assert_eq!(
            tuned.find_all(&key(0), &cancel).unwrap(),
            table.find_all(&population, &key(0))
        );
        assert_eq!(
            clock.calls.load(Ordering::Relaxed) - trials,
            usize::from(!lose_hit)
        );
    }
}

#[test]
fn s41_small_tables_bypass_dispatch_and_limits_are_never_raised() {
    let table = table(64);
    let population = population();
    let cancel = AtomicBool::new(false);
    let clock = Timings::new([1.; 9]);
    for (chunk, workers) in [(0, 1), (4097, 1), (1, 0), (1, 65)] {
        assert!(
            table
                .sandbox(
                    &population,
                    &[key(0)],
                    &clock.host(),
                    LookupLimits { chunk, workers },
                    &cancel
                )
                .is_err()
        );
    }
    assert!(
        table
            .sandbox(&population, &[], &clock.host(), LIMITS, &cancel)
            .is_err()
    );
    let tuned = table
        .sandbox(&population, &[key(0)], &clock.host(), LIMITS, &cancel)
        .unwrap();
    assert_eq!(tuned.method(), LookupMethod::Loop);
    assert_eq!(tuned.find_all(&key(0), &cancel).unwrap().len(), 43);
    assert_eq!(clock.calls.load(Ordering::Relaxed), 0);
}
