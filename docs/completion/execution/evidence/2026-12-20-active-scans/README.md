# CH26 row 23 and S14 · active pattern comparisons

Two native cycles on the same specimen could both enter the scorer
with `scanLimit=1`. The initial raft search capped workers per call, while
the process counter used a fixed ceiling of 1,000. Attached comparisons
and idle mutation also ran outside that counter. The new shared native
budget covers the actual comparison paths below. All 163 C0 rows stay
open. The [earlier CH26 mapping](../2026-12-20-ch26/README.md) and its
checker remain tied to their original source revision.

## What is bounded

[R23, I14 and section 20.6](../../../sources/studio.md#206-global-deep-scan-limit)
distinguish simultaneous comparisons from admitted candidates. The
[separate v3 broker](../../scoring-orchestration-v3-profile.md) tests
logical leases and admission. The shipped path here uses text-v2 and
the [native scheduler](../../../../../specimen-studio/native/specimen-core/src/scheduler.rs).

| Path | Scope of the permit |
| --- | --- |
| Initial search, including a residual Type A cycle | Each raft predicate takes one permit and releases it on return. A cached score is reused in voting. The worker count remains separately limited. |
| Attached remainder | The engine calls the host directly under one permit after the initial scan. Negated skips avoid the call. |
| Idle mutation | Pattern-to-donor text comparisons use the same pool. Literal slot alignment is a separate operation. PHAGY cleanup alone performs no pattern scan. |
| Desktop analyze and runVisual | Matching a stored visual is gated. Decoding, focus and OCR run separately. Supplied scores can traverse a gated predicate without invoking the text scorer. |
| Browser WASM | The serial host uses cooperative traversal. The independent browser check measures coverage, score counts and worker results. It establishes no cross-tab or cross-process global permit pool. |

The [native host](../../../../../specimen-studio/native/specimen-core/src/host.rs)
keeps the existing search API. Two defaulted internal host methods carry
the active ceiling separately from workers and allow a single comparison
outside a raft. A process shares one FIFO permit queue across native
callers. The host lacks a stable specimen identifier at this boundary.
The implementation therefore applies the tightest active ceiling,
conservatively limiting unrelated work in the same process while jobs
overlap. A waiting lower ceiling drains earlier work before taking a
slot. Later callers cannot jump the queue. Cancellation removes a waiting
ticket. An active callback retains capacity until return and its
cancelled chunk cannot advance the checkpoint. This leaves state-job
priority and the job admission queue intact.

## Observed controls

The [native tests](../../../../../specimen-studio/native/specimen-core/src/scheduler/comparisons.rs)
pause real permit holders immediately before their predicates. Channels
coordinate the interleavings. A timeout is a failure guard, never a timing
measurement. These count reserved in-flight comparisons, including a
held callback. They do not measure parallel CPU execution or throughput.

- At a configured limit of one, the second native cycle now waits.
  A held attached comparison blocked mutation, a second cycle and
  stored-visual comparison. Cancelling the second cycle removed only its
  ticket. Mutation then entered ahead of visual matching. A malformed
  visual was refused and a later valid cycle completed.
- With a limit of two, two permits were occupied. A request at one
  waited, then entered alone. The original search covered 1,002
  candidates at checkpoints 256, 512, 768 and 1,002 and returned
  “Answer 1001”. Cancelling a queued cursor left its previous checkpoint
  and ordered hits intact. Resuming yielded indices 1 and 3.
- Cancelling a held comparison kept the slot occupied until it returned.
  A retry succeeded. The product rejected configured limits 0 and 1,001
  and accepted 1,000. The test used at most two controlled active slots.
  It did not saturate 1,000 native workers. The product validates
  settings before dispatch. An empty adapter call on its own is not a
  validation interface.
- [Chrome](../../../../../specimen-studio/tests/worker-transport.e2e.mjs)
  checked both inline WASM and the release worker against the same
  generated original patterns. Both reached all four checkpoints,
  reported 1,002 search text scores and zero repeated vote scores,
  and returned only n1001 with the same answer.

The [desktop commit path](../../../../../specimen-studio/src-tauri/src/main.rs)
previously checked cancellation before waiting for the store. With a
confirmed contended lock, cancellation while waiting still advanced the
reopened revision from one to two. The check now runs again after
acquiring the lock on run, review, maintenance and runVisual. The
controlled test retained revision one and the full snapshot after
reopen. The decision is the final check before Store::commit. A
cancellation arriving after that decision does not roll back the write.
The caller receives the actual commit outcome.

## Reproduce

In `specimen-studio/` use the pinned toolchain with installed WASM,
Bun, Chrome and cached dependencies. Run the commands sequentially.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=$(mktemp -d ../../.work/codex-wdbx-scan-review.XXXXXX)
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --offline --locked -p specimen-core --lib scheduler::comparisons:: -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --offline --locked -p wdbx-studio-desktop -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 bun run check
crew run codex-wdbx-review -- nice -n 12 bun tests/worker-transport.e2e.mjs --profile "$scratch"
```

From the WDBX root run
`python3 docs/completion/execution/evidence/2026-12-20-active-scans/check_sources.py`.
The [reviewed delta](reference-delta.json) identifies 119 current SHA
fields across 52 requirements. Scheduler changes affect six inspected,
six implementation and four existing unit-test pointers. Engine changes
affect 47 inspected and 22 implementation pointers. Search changes affect
30 inspected and four implementation pointers. The old implementation
and test classifications, their meanings, contracts and all historical
packets remain unchanged. The checks verify all 332 prior input files
at a77bb60 and current register bytes separately.

## Local evidence

The following are local crew log suffixes for 2026-12-20. The comparison
and store-lock controls first demonstrated the failures against the prior
logic with test instrumentation. They were rerun after each correction.

| Receipt | Observation |
| --- | --- |
| `043339-66356` | Before the fix, second comparison admitted at a configured limit of one |
| `043948-91182` | All four focused native comparison tests passed |
| `044344-432`, `044401-1099`, `044423-1777` | Durable cancellation failure, focused correction and all five final desktop tests |
| `044031-93004`, `044419-1795` | Studio lint and final native checks passed |
| `044101-93734` | 398 native tests passed. One qualified-GPU case skipped. |
| `044235-97670`, `044251-98144`, `044255-92992` | Browser build, 244 Bun tests, Chrome worker and UI checks passed |
| `044455-3374`, `044456-3404`, `044456-3410`, `044456-3425`, `044457-3361` | Source checks, C0, completion contracts, execution register and 33 verifier tests passed |

The final cancellation recheck affects only the desktop binary. Native
checks and the desktop suite ran again after that change. No ABI crate
or browser contract was changed. The native process gate covers the
Studio routes above. Cross-process scheduling, integrations using a
different host adapter, independent qualification and operational load
testing remain outside this evidence.
