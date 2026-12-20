//! Synthetic S41 observations for scripts/check-lookup-parity.js.
//! This example has its own WASM module. It never links into Studio.
use specimen_kernel::{
    Result,
    host::{Env, Host},
    identity::*,
    language::Expr,
    search::{Search, Sequential},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

fn key(k: u8) -> PatternKey {
    PatternKey::new("fixture", "text", "low", [k; 32])
}

fn populate(scope: &Population, count: u128) -> HybridTable {
    let mut table = HybridTable::default();
    let outside = Population::new("other", "specimen", "pattern");
    for i in 0..=count {
        let expr = vec![Expr::Text {
            value: format!("value {i}"),
        }];
        table
            .insert(
                EntryRecord {
                    population: if i == 0 {
                        outside.clone()
                    } else {
                        scope.clone()
                    },
                    node: NodeRef(i + 1),
                    reference: EntryRef(1000 + i),
                    key: key(u8::from(i != 0 && i % 3 == 0)),
                    original: format!("case {i}"),
                    ast: ActionAst {
                        bind: expr.clone(),
                        alternatives: vec![Alternative {
                            action: expr,
                            inhibited: false,
                            weight: 1.,
                        }],
                    },
                    resource: None,
                },
                None,
            )
            .unwrap();
    }
    table
}

#[derive(Default)]
struct Trial {
    scenario: u32,
    reads: AtomicUsize,
    dispatches: AtomicUsize,
}

impl Env for Trial {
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
        // Median timing across three runs. Give the loop one slow outlier.
        let [simple, index, rafts] = match self.scenario {
            2 => [105., 100., 200.],
            3 | 4 => [12., 15., 1.],
            _ => [104., 100., 200.],
        };
        let end = self.reads.fetch_add(1, Relaxed).div_ceil(2);
        [
            simple, index, rafts, simple, index, rafts, 1000., index, rafts,
        ][..end]
            .iter()
            .sum()
    }
}
impl Search for Trial {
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
        let dispatch = self.dispatches.fetch_add(1, Relaxed) + 1;
        let mut hits = Sequential.find_all(len, predicate, chunk, workers, cancel, progress)?;
        if self.scenario == 4 && dispatch == 1 {
            hits.reverse();
        }
        if self.scenario == 11 && dispatch == 9 {
            cancel.store(true, Relaxed);
        }
        Ok(hits)
    }
}

fn observe(scenario: u32) -> [u8; 4] {
    let scope = Population::new("tenant", "specimen", "pattern");
    let count = if scenario == 0 { 64 } else { 65 };
    let table = populate(&scope, count);
    let trial = Trial {
        scenario,
        ..Trial::default()
    };
    let host = Host {
        env: &trial,
        search: &trial,
        accel: None,
    };
    let cancel = AtomicBool::new(scenario == 10);
    let mut limits = LookupLimits {
        chunk: 7,
        workers: 3,
    };
    let mut queries = vec![key(0), key(1), key(2)];
    match scenario {
        5 => queries.resize(32, key(0)),
        6 => queries.resize(33, key(0)),
        7 => queries.clear(),
        8 => limits.chunk = 0,
        9 => limits.workers = 65,
        _ => {}
    }
    let dispatches = || u8::try_from(trial.dispatches.load(Relaxed)).unwrap();
    let result = table.sandbox(&scope, &queries, &host, limits, &cancel);
    let probes = dispatches();
    let tuned = match result {
        Ok(plan) => plan,
        Err(e) => {
            return [
                match e.code.as_str() {
                    "BudgetExceeded" => 4,
                    "Cancelled" => 5,
                    _ => panic!("unexpected error {e}"),
                },
                0,
                probes,
                0,
            ];
        }
    };
    let method = match tuned.method() {
        LookupMethod::Loop => 1,
        LookupMethod::Index => 2,
        LookupMethod::Rafts => 3,
    };
    let mut first = 0;
    for k in 0..=2 {
        let expected = (1..=count)
            .filter(|i| u8::from(i % 3 == 0) == k)
            .map(|i| EntryRef(1000 + i))
            .collect::<Vec<_>>();
        let hits = tuned.find_all(&key(k), &cancel).unwrap();
        assert_eq!(hits, expected);
        if k == 0 {
            first = u8::try_from(hits.len()).unwrap();
        }
    }
    let calls = dispatches();
    cancel.store(true, Relaxed);
    assert_eq!(
        tuned.find_all(&key(2), &cancel).unwrap_err().code,
        "Cancelled"
    );
    assert_eq!(dispatches(), calls);
    [method, first, probes, calls - probes]
}

// SAFETY: the standalone test module owns this unique export. The ABI
// consists of two scalar values, with no memory shared across the call.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn studio_lookup_observation_v1(scenario: u32) -> u32 {
    u32::from_le_bytes(observe(scenario))
}

fn main() {
    let rows = (0..12).map(observe).collect::<Vec<_>>();
    println!("{}", serde_json::to_string(&rows).unwrap());
}
