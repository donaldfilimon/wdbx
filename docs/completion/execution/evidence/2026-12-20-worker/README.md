# Studio browser worker transport and cancellation

This follow-up covers the dispatch gap in the [sixteen-case review](../2026-12-20-review/README.md)
and the [earlier S18/S37 replay](../2026-12-20-trace-idle/README.md).
The historical receipts retain their original revisions. The frozen
register still has 163 open C0 rows with unknown qualification.

## Failure and fix

On `1ef9bb7c3aa7001cb411eb2b38fe62bed4e2c3a0`, a cycle and a context
review shared one worker. Cancelling the cycle on its first live trace
terminated the worker. The cycle rejected with `AbortError`. The review
was still pending at the two-second browser deadline, even though a
replacement worker answered the next cycle correctly. The same
[regression case](../../../../../specimen-studio/tests/worker-interruption.test.js)
timed out after five seconds in Bun.

The [client](../../../../../specimen-studio/lib/specimen/kernel.ts)
now gives each worker its own abort signal. All requests still waiting
on that worker receive its cancellation or failure. A completed request
detaches its handlers. A message that fails structured cloning detaches
them too, so aborting that unsent request cannot kill future work. The
client also rechecks cancellation after waiting for an inline restart.
The worker protocol and exported functions are unchanged.

Both requests now reject with `AbortError` on shared cancellation.
Only one trace reached the cancelled callback. The original specimen
was unchanged. A fresh worker returned `4` for the arithmetic retry.
No automatic resubmission occurs. Other checks covered pre-cancellation
without dispatch, `DataCloneError` on an unsent request, a deliberately
malformed review that returned `Trap`, and a successful simultaneous
cycle and review on the same recovered worker.

## Replay

From `specimen-studio/`, use the pinned Rust toolchain with WASM support,
Bun, installed offline dependencies and the local Chrome channel. Supply
a private scratch directory. The script always opens a fresh child
profile under that directory and removes it on exit.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=../../.work/codex-wdbx-worker-review
mkdir -p "$scratch"
crew run codex-wdbx-worker-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-worker-review -- nice -n 12 bun run build
crew run codex-wdbx-worker-review -- nice -n 12 bun test tests/worker-interruption.test.js tests/kernel-worker.test.js tests/node-boundary.test.js tests/trace-idle.test.js
crew run codex-wdbx-worker-review -- nice -n 12 bun tests/worker-transport.e2e.mjs --profile "$scratch"
```

The [Playwright runner](../../../../../specimen-studio/tests/worker-transport.e2e.mjs)
checks the built Studio chunk for both asset URLs and verifies the
WASM bytes against the local release build. Chrome runs headlessly with
offline mode enabled. Playwright serves only an empty document, the
[browser probe](../../../../../specimen-studio/tests/worker-probe.js)
bundled in memory with the current client source, and the built worker
and WASM assets. Unexpected requests fail the check. No server or
installed user profile is used.

## Observations

The inline control started zero workers and sent zero messages. The
production worker path used one worker for nine cycles and four reviews.
The runner checked the actual worker URL, every job and result ID, and
the live Compose message for each cycle. The following projections
matched the inline control.

| Cases | Measured result |
|---|---|
| CH01, CH02, CH04, CH26 | One address covered 23 nodes and 42 candidates. Checkpoints were 13, 26, 39 and 42. Missing input had no vote. Two exact readings each had confidence 100 and distinct contributors. Negative feedback on the alias left 22 nodes and preserved the original entries. Full insertion, duplicate insertion and repeated feedback were refused. |
| S18 | For 0, 1, 2, 4 and 1,024 side resources, observed post-index visits were 0, 2, 4, 6 and 6. Only the live Compose step carried visits. The stored history did not. This excludes index construction and measures no latency. |
| S37 | The controlled timer fired at active intervals of 60, 90, 120 and 75 seconds. PHAGY and mutation alternated. Five alternatives became four on the first mutation, and the single lineage record survived subsequent cleanup and scan. |

The existing [idle driver](../../../../../specimen-studio/tests/idle-driver.js)
runs the actual scheduler in Bun with a controlled clock. Each scheduled
event runs the browser client on the original pattern pair and a separate
variant with a type B observer. Maintenance is synchronous on the page.
Only the observer variant triggers asynchronous context review. Across
four reviews, two repeated unmet inputs produced one pending proposal
with evidence count two. Edits, feedback and document validation also
run inline. There is no worker claim for those operations.

These are client and transport checks on synthetic JSON. They exclude
the rendered React interface, browser disk persistence, background-tab
timing, unreported process termination, other browser engines, deployment
and independent release qualification.

## Local build identity

The final Chrome 159.0.8154.113 replay used the two assets referenced
by `studio-bNDKk1ov.js`. The following SHA-256 values describe that
specific build and the client source bundled with the test.

| Input | SHA-256 |
|---|---|
| `lib/specimen/kernel.ts` | `5c2b73166880433e5aed348dc2dc5ce80b8c1db76fc39e4e3f9c339eeebf0034` |
| `lib/specimen/kernel-worker.ts` | `1494952934e2bcfa20beb3303efa5c104b1867729930f4cc88817f5ebe5b9faf` |
| `kernel-worker-BxeoyPpm.js` | `ac98339512615f78e286c202a5be0805d6bcf61af0ebc242972e5c26ee42da75` |
| `specimen_wasm.ygglLYkr.wasm` | `297aad4e6c0bf635ef19bf888648beddf222094ab6af39ee990545f15a8c8990` |

The focused Bun suite passed 6 tests across 4 files. Studio lint and
native checks passed. The native suite passed 387 tests with one
qualified-GPU case skipped. The browser build and all 239 Bun tests
passed. The separate Playwright replay also passed. The Rust build
retained its debug-stripping and future compatibility warnings, and
Vinext reported unknown static route classification.
