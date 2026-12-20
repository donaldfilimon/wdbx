# S18 and S37 on the Studio desktop and WASM hosts

These are synthetic observations on the Studio code at
`7c62424742c050685fc0edbbf68a213171bb365b` plus five fixture and test
paths. All 163 frozen entries remain open at C0 with unknown qualification.
The earlier [S16 and S28 proposal](../2026-12-20-cycle/README.md) still
checks its original source and evidence commits. No earlier receipt or
checker was retargeted to accept this change.

## Reproduce

From `specimen-studio/`, use Rust 1.99.1 and Bun with the locked dependencies,
local desktop build prerequisites and existing runtime binaries. Both tests
use the [same synthetic fixture](../../../../../specimen-studio/conformance/trace-idle-v1.json).
Run these steps serially. The native test uses fresh temporary profiles and
does not launch an installed application.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
crew run codex-wdbx-trace -- nice -n 12 sh scripts/pinned-cargo.sh test --locked --offline -p wdbx-studio-desktop trace_idle:: -- --nocapture --test-threads=1
crew run codex-wdbx-trace -- nice -n 12 bun run build:wasm
crew run codex-wdbx-trace -- nice -n 12 bun test tests/trace-idle.test.js
```

Compare the compact JSON after each `trace-idle-v1 S18` and
`trace-idle-v1 S37` marker in the full command logs. Both hosts independently
assert the fixture's expected arrays. Compare only those observations.
Independent clocks, identifiers and a native context-review event can differ.

## S18. Trace side-resource retrieval

The [desktop invocation test](../../../../../specimen-studio/src-tauri/src/trace_idle.rs)
runs Studio's actual `invoke` handler with a Tauri progress channel.
The [WASM test](../../../../../specimen-studio/tests/trace-idle.test.js)
runs the production kernel client in process with worker dispatch off.
Each requires exactly one live Compose step containing the candidate
count. Both verify that the live count is absent from persisted history.
The native test closes and reopens the WDBX store. The browser test
round-trips JSON through Studio validation.

The observed columns are resource count, post-index visits, node comparisons,
selected resource references and ATP valence.

| Resources | Visits | Comparisons | Selected references | Valence |
|---:|---:|---:|---|---:|
| 0 | 0 | 1 | None | 0 |
| 1 | 2 | 1 | None | 0 |
| 2 | 4 | 1 | a | 0 |
| 4 | 6 | 1 | a | 0.1 |
| 1,024 | 6 | 1 | a | 0.1 |

The first resource collides with the input's address but has the wrong
word order. Both lookups inspect it and neither consumes it. A matching
dictionary original, a charge and an alias then contribute their own
effects. The additional 1,020 unrelated entries did not increase visits.
Index construction is excluded. The count does not measure total work,
latency or every retrieval path. An initial comparison distinguished Rust
floating zero from JavaScript integer zero. The native test normalizes
only exact zero when printing this projection and retains every nonzero
value.

## S37. Idle scheduling and persistence

The [driver](../../../../../specimen-studio/tests/idle-driver.js) runs the
production TypeScript scheduler on a controlled clock. The browser uses
its decisions directly in the WASM maintenance operation. The desktop
test asks Bun to generate the sequence with that same driver and feeds
the observed modes to the native command handler. It reopens the store
after each commit. No other UI callback or wall-clock timing is simulated
as a measured outcome.

| Eligible idle time | Mode | Observed event | Recipient slots | Mutation records |
|---:|---|---|---:|---:|
| 60 seconds | PHAGY | PHAGY completed | 5 | 0 |
| 90 seconds | Mutation | Markov remix committed | 4 | 1 |
| 120 seconds | PHAGY | PHAGY completed | 4 | 1 |
| 75 seconds | Mutation | Mutation scan completed | 4 | 1 |

Foreground work paused the first timer after 20 seconds. The remaining
40 seconds survived a 180-second pause. The driver invokes the stale
callback and the final stopped callback, checks that neither spends a
draw, and checks for overlapping timers. Every event uses a fresh interval
and a separate coin. A real mutation remixes slot w0 and retires w4.
Subsequent cleanup and a second mutation scan preserve that history.

The desktop handler additionally refused an occupied maintenance lease,
a stale revision and a cancelled request. The snapshot was unchanged
and the job registry emptied. These checks leave actual desktop and
browser event-loop timing, worker dispatch, long-running scheduler fairness,
installed package behavior and cross-platform execution for separate review.

## Measured evidence on the local Mac

The two host logs matched the expected compact JSON byte for byte. For
reproduction, hash only the UTF-8 array after each marker, without the
space before it or a trailing newline. Changing the 1,024-row visit count
or reusing the first delay for the second event was rejected separately
for each host in an in-memory comparison.

| Observation | SHA-256 |
|---|---|
| Shared fixture | `f913551e43f46280a1418d486de07c480a5e1c1957fc63e5a4ff2d4044ab619d` |
| S18 projection | `a39538b6685644df5c48218f3064a2ed060e15ed003c03615ab3bb0691a51bae` |
| S37 projection | `3632eca18eb719ca45a9838faab1ebbea8ad82d15aedaf9e6866a5eb55df5776` |

The full Studio gates passed with Rust 1.99.1. `bun run check` passed
235 browser tests and the build. `bun run test:native` passed 384 tests
and skipped the qualified-GPU case. The separate desktop invocation
suite passed all three tests. `bun run lint` and `bun run check:native`
passed. Existing debug-strip warnings, the block compatibility notice
and uncertain static route classification remain separate from these
observations. Both completion validators passed. No product behavior,
ABI input, previous evidence artifact or qualification label changed.
