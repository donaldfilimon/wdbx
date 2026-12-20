# Synthetic retrieval study on 2026-12-20 UTC

The existing Rust evaluator already compares vector and evidence-aware
retrieval. Its deterministic report leaves both latency and peak memory
empty. This local study adds a separate release worker and a process-level
profiler. It changes no runtime defaults, store implementation, protocol,
ranking library, fixture or expected quality metric.

## Measured results and limits

The measured fixture contains 12 synthetic query families. Each family
returns 12 exact-index candidates before the common filter and 11 after
filtering. The two arms received identical candidates in identical order.
The existing `evaluation::run` measurement and outcome matched the pinned
expectation. All per-family top selections and dispositions also matched.

| Measured on the frozen fixture | Plain vector | Evidence-aware |
|---|---:|---:|
| Repeated failures | 8 of 12 | 0 of 12 |
| Stale reuses | 8 of 12 | 0 of 12 |
| Applicable first choices | 3 of 12 | 5 of 12 |
| Unsigned reuses | 1 of 12 | 7 of 12 |

The failure and stale counts can overlap. The two gains do not establish
general quality. The evidence-aware arm selected more unsigned records,
and seven of its first choices were outside the applicable set. The corpus
deliberately places problematic near-neighbors close to the query. It is
synthetic and frozen, with no user data or training. An unsigned record can
survive the existing eligibility rules. Neither method changed those rules.

| Measured on this shared host | Plain vector | Evidence-aware |
|---|---:|---:|
| Warm search samples | 960 | 960 |
| Search p50 | 12.459 µs | 14.625 µs |
| Search p95 | 18.750 µs | 34.291 µs |
| Search p99 | 61.042 µs | 144.125 µs |
| Worker peak RSS p50 | 6.578 MiB | 6.609 MiB |
| Worker peak RSS range | 6,881,280–6,963,200 bytes | 6,782,976–6,995,968 bytes |
| Setup p50 for corpus loading | 0.399 ms | 0.510 ms |
| Setup p50 for ledger construction | 907.932 ms | 963.329 ms |
| Setup p50 for canonical projection | 8.649 ms | 10.276 ms |
| Setup p50 for index construction | 0.036 ms | 0.055 ms |

**No speed or memory advantage is established.** The Apple M5 host had
10 logical CPUs and recorded one-minute load averages of 287.9–304.0,
with two to three compiler processes at the sampling boundaries. The
measurements include scheduling delays and can vary substantially. They
cannot predict production latency, memory use or throughput.

## Method

- The release build used Rust 1.99.1 on arm64 Darwin 27.3.0. The Python
  driver used version 3.15.3. Input and executable digests, trial order,
  raw timings and host load are in [retrieval.json](retrieval.json).
- A separate reference worker runs the original evaluator. Eight new child
  processes form four pairs. Pair order alternates vector first, then
  evidence first. A worker reads only the pinned fixture, builds the
  canonical synthetic ledger, materializes the canonical projection, and
  inserts the same frozen vectors into `ExactIndex`. The projection is
  shared setup for both methods because the eligibility filter needs it.
- Two passes warm every family. Twenty timed passes rotate the starting
  family identically in both arms. Query timing includes vector conversion,
  exact cosine search, checking receipt and member eligibility through the
  existing API, top-choice selection and result allocation. The vector method
  selects the first eligible cosine hit. The evidence method uses the
  canonical tier, then cosine and record ID. The public evaluator supplies
  the quality oracle. The example times its own narrower top-choice path.
- The timer excludes process startup, setup, IPC, output serialization,
  reference scoring, comparisons, explanation generation and ablations.
  A missing mandatory result or any divergence in ordered candidates,
  selected ID, disposition, family, corpus digest or ledger digest aborts
  the comparison. Each repeated query must match the worker's first answer.
- Peak RSS uses `wait4` on each individual worker and includes startup,
  setup, query execution and output. It excludes the parent and reference
  process. These are whole-process high-water marks. The script handles
  Darwin byte and Linux KiB units separately. Only Darwin was measured.
  Quantiles are nearest ranks, with four peak-memory samples per arm.
- The numbers above reflect this local run only. A controlled rerun needs
  an otherwise idle host and a separately named result. End-to-end service
  costs, cold queries, a held-out corpus, multi-host behavior and a trained
  neural retrieval system remain unmeasured.

## Reproduce

Run from the WDBX root with the pinned rustup tools and Python 3 on PATH.
The output path must be new. Use the machine's coordination wrapper around
each command when working in a shared checkout.

```sh
CARGO_BUILD_JOBS=1 nice -n 10 cargo build --locked --offline --release -j1 -p abi-wdbx --example paired_retrieval
python3 -m unittest discover -s tools/tests -p test_profile_retrieval.py
python3 tools/profile_retrieval.py --profile retrieval-replay
```

The final command prints JSON. Pass `--output NEW_FILE` to retain a separate
result. The checked-in run used source base `5f2fb7b` plus the example and
driver digests in its report. The release build emitted a debug-stripping
warning from rust-objcopy. The worker ran and reproduced the reference.
Four driver unit tests passed, including deliberate mismatches and invalid
sample checks. The root `bash tools/check.sh` gate passed 1,244 Rust tests
and 96 Python witness tests. The normal lint configuration passed, including
the new example. A separate `-D warnings` experiment stopped on 38 existing
library warnings. The gate intentionally reports those as warnings.

## Interface inventory

The repository CLI is `crates/abi-wdbx/src/bin/wdbx/main.rs`. Its implemented
commands are `typed inspect` and `typed commit`. Eleven existing synthetic
process tests passed. These commands operate on the typed host ledger.
Studio separately ships a terminal client and browser/native application.
The evaluation driver is a local study tool. It does not expose a general
database SDK, train a model, configure a user store or publish a service.

No installable Python WDBX package or Python FFI binding was found in this
checkout. Existing Python witnesses and fixture generators have narrower
purposes. The active Python interpreter could not locate `wdbx`,
`abi_wdbx` or `wdbx_sdk`. These checks do not establish whether an earlier
ZIP or a planning prompt was delivered outside this workspace.
