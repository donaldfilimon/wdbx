# S37 mutation sampling across idle ticks

## Requirement and scope

[Studio §19.2 and §19.3](../../../sources/studio.md#192-idle-scheduler)
require a fresh interval and a mode choice for each eligible idle event.
A tag event chooses a sparse random group of nodes. The
[mutation design](../../../designs.json) limits that group to eight.
[Section 23.3](../../../sources/studio.md#233-budget-interaction) separately
discusses scheduling work under load. Neither rule guarantees that a
particular node or pair must appear by any given tick.

The [earlier timer replay](../2026-12-20-trace-idle/README.md) verified
intervals and mode selection. This replay tests a separate issue inside
the tag operation. On `ca89b66fd59f6211651f879107cfd710951ba9bd`,
the operation shuffled from the same saved seed every time. Five
successive mutation tags in the original WASM client kept seed 104729
and found no mutation. Explicitly supplying seed 2718369733 on the same
input allowed the omitted pair to remix. Extracting the unchanged
shuffle into a private helper then reproduced the identical ordered
sample `[4,9,2,3,1,5,7,6]` four times in Rust.

## Correction

The [kernel](../../../../../specimen-studio/native/specimen-kernel/src/engine.rs)
now returns the bounded continuation of its existing generator on
completed tag operations, including unsuccessful searches. No new
state field, entropy source or scheduler policy was added. With fewer
than two nodes there is no draw, so the seed stays unchanged. PHAGY
alone consumes no shuffle draw. Cancellation is checked during long
shuffles, during pair selection and before returning the tag result.
A rejected operation cannot advance the caller's saved snapshot.

**The seed is shared.** A committed tag can change subsequent cycle
jitter, weighted vote choices, soft attachment choices and
[feedback coins](../../../../../specimen-studio/native/specimen-kernel/src/mutate.rs)
even if it changed no node. Replay must preserve the starting snapshot,
seed and event order. Reapplying the same seed to the same initial
specimen repeats its draw. The host clock and identifiers are outside
the deterministic observation. A host can also perform a context
review after maintenance. That review's independent effects are outside
the PHAGY-only control.

The shuffle still visits the population. Only the selected group is
capped at eight, with a single successful slot remix per tag. Group
order can repeat by chance. These observations establish no latency
improvement, fixed coverage deadline or general scheduling fairness.

## Results

The [fixture](../../../../../specimen-studio/conformance/idle-sample-v1.json)
inserts the two earlier S37 nodes into a ten-node population. The weak
recipient is at index 0 and its stronger donor at index 8. The sample
ends before either appears on the first tag. Both are present on the
second tag, which remixes slot w0 exactly once.

| Mutation tag | Ordered indices | Next seed | Mutation records |
|---:|---|---:|---:|
| 1 | 4, 9, 2, 3, 1, 5, 7, 6 | 2718369733 | 0 |
| 2 | 0, 6, 3, 4, 8, 7, 2, 5 | 3252623212 | 1 |
| 3 | 3, 5, 4, 8, 7, 6, 9, 2 | 2965152510 | 1 |
| 4 | 8, 2, 9, 7, 5, 4, 6, 3 | 1554589431 | 1 |

Rust calls the same private shuffle helper as the tag operation to
check ordered indices and distinctness at populations of 0, 1, 7, 8,
9, 10 and 100 under three explicit seeds. The three hosts below
independently check each returned seed, mutation count and resulting
action. The observed action was “one two gamma zeta together in this
place”. The hosts do not export the internal indices.

- The [desktop invocation test](../../../../../specimen-studio/src-tauri/src/trace_idle.rs)
  executes eight scheduled operations, closing and reopening the native
  store after every one. A busy lease, stale revision and pre-cancelled
  job all leave the original snapshot unchanged.
- The [WASM test](../../../../../specimen-studio/tests/idle-sample.test.js)
  drives two rounds of the existing paused/resumed timer fixture and
  restores JSON after each operation. It checks explicit seed replay.
- The [Chrome check](../../../../../specimen-studio/tests/idle-sample.mjs)
  loads a synthetic file through the rendered Studio dialog and uses
  five cold launches of one disposable profile. A controlled browser
  clock advances two 60-second intervals per round. The scheduler
  receives 0.25 for PHAGY then 0.75 for mutation. The test reads
  IndexedDB after each operation and checks both records after each
  restart. The fifth launch verifies the final pair. Pattern-only
  maintenance runs inline in WASM. The existing separate worker check
  exercises context review for an observer.

## Reproduce

From `specimen-studio/`, use the pinned Rust toolchain with WASM support,
installed desktop prerequisites, cached dependencies, Bun and Chrome.
Run these commands sequentially with a private scratch directory.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=../../.work/codex-wdbx-s37-review
mkdir -p "$scratch"
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --locked --offline -p specimen-kernel --lib s37_ -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --locked --offline -p wdbx-studio-desktop trace_idle:: -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-review -- nice -n 12 bun test tests/idle-sample.test.js
crew run codex-wdbx-review -- nice -n 12 bun run build
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --idle --profile "$scratch"
```

Compare the `s37-replay-v1` arrays from desktop, WASM and Chrome. From
the repository root, run `python3 docs/completion/execution/evidence/2026-12-20-s37/check_sources.py`.
Pass `--receipts` followed by those three full log paths in that order
to compare the observations with the fixture.

The [reviewed delta](reference-delta.json) changes 69 current engine
hashes across 47 rows. The 47 inspected and 22 implementation pointers
are the same ones checked previously. All 163 rows remain open at C0.
The S18 packet and its historical checker retain their original bytes.
The new checker resolves the old register and 332 inputs at the S18
commit, then checks the current byte delta. This preserves the earlier
checker’s revision boundary. No ABI crate or release classification changed.

## Local checks

Studio lint and native checks passed. The native suite passed 392 tests,
with one qualified-GPU case skipped. All three desktop invocation
replays and 243 Bun tests passed. Chrome 159.0.8154.113 passed the
five-launch sample replay, worker transport, cold persistence and
interrupted-import checks. The broader Chrome suite passed the core
workflows, accessibility checks at three widths, component checks and
seven usability scenarios. No cross-engine, multi-host, physical
durability or release qualification follows from this result.
