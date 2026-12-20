# S24 · ATP decay after a wall-clock correction

On `0bb7e18`, moving a disposable host clock back by five seconds during
cooldown, closing the Store and returning to the original instant decayed
the same five seconds twice. The same effect appeared after expiry and
in WASM after JSON restoration. No machine clock was changed.

## Measured behavior

Each run used the [existing S24 stimulus](../../../../../specimen-studio/conformance/state-transitions-v1.json)
and a [separate clock sequence](../../../../../specimen-studio/conformance/atp-clock-v1.json).
The second command at T released intensity to 0.45 and set a deadline
of T + 30,000 ms. The table shows selected rows from the same 17-step
sequence. Intensity is rounded to nine decimal places.

| Host time relative to T | Before | Corrected |
| --- | ---: | ---: |
| 10,000 ms | 0.425681761 | 0.425681761 |
| 5,000 ms | 0.425681761 | 0.425681761 |
| Back to 10,000 ms | 0.414019987 | 0.425681761 |
| 29,999 ms after another rewind | 0.322442672 | 0.380918892 |
| 30,000 ms, first recharge | 0.522440881 | 0.580916776 |
| 30,001 ms | 0.522437979 | 0.580913549 |
| After going back to 30,000, then 29,999 and returning to 30,001 ms | 0.522432174 | 0.580913549 |
| 31,000 ms | 0.519540706 | 0.577698409 |
| Back to 31,000 ms via 30,001 ms | 0.516665242 | 0.577698409 |

## Scope of the correction

The [active cycle](../../../../../specimen-studio/native/specimen-kernel/src/engine.rs#L899)
still clamps negative elapsed time to zero. It now retains the last applied
ATP timestamp for a rewind of up to and **including** one configured
`atpCooldownSeconds` interval. This reuses the existing 30-second default
and 1–3,600 second clamp. It is a local bound for the decay calculation
on either side of expiry. The interval is evaluated from the saved
timestamp, so consecutive backward steps cannot move that bound forward.

The observed wall clock still determines charge eligibility and the
absolute release deadline. At 29,999 ms a matching stimulus is blocked.
The matching stimulus at 30,000 ms adds 0.2 intensity and 0.1 valence.
Later probes at or above the deadline use a quiet prompt. The rewind
below the deadline still uses the matching stimulus. No clock step adds
an extra charge. A distinct eligible prompt can still charge at the same
instant as a previous one, as demonstrated by the two initial commands.

For a larger rewind, including a save dated a year ahead, the cycle
retains the previous fallback. It records the current time and resumes
decay on later cycles. An independently recorded future cooldown remains
in effect until its original deadline. This does not correct arbitrary
clock skew or recover time lost to a jump larger than the interval.
There is no schema change, new timeout, change to forward decay, or
adoption of the separate [private ATP profile](../../atp-v3-profile.md).

## Test boundaries

The [native test](../../../../../specimen-studio/native/specimen-core/tests/state_transitions.rs)
uses a controlled host clock and a fresh writer after every committed
step. The [WASM test](../../../../../specimen-studio/tests/state-transitions.test.js)
controls the time supplied to the in-process kernel, restores through
Studio's JSON validator and restores the host clock function in a
`finally` block. On both hosts each ATP state must equal the state from
a monotonic control that skips the backward probes. Jitter is checked
both enabled and disabled. The last step advances by nearly a day.

Ten additional cases exercise the default, an explicit seven seconds,
both clamp endpoints and two distant-future saves. At each bound the
previous timestamp survives. At one millisecond beyond it the clock
resumes at the current sample. A charge remains possible during a rewind
when there is no active cooldown. The original forward-only S24, S32
and S36 fixtures remain unchanged.

For replay, run from `specimen-studio/` using a fresh empty private
`PROFILE`, a crew `TAG`, the pinned Rust toolchain, local WASM target and
cached dependencies.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
clock_check() {
  crew run "$TAG" -- nice -n 15 sh -euc '
    test "$1" = --profile && test -d "$2" || exit 1
    export TMPDIR="$2" WDBX_STUDIO_TEST_DATA="$2"
    shift 2
    exec "$@" </dev/null
  ' s24-clock --profile "$PROFILE" "$@"
}
clock_check sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test state_transitions -- --nocapture --test-threads=1
clock_check bun run build:wasm
clock_check bun test tests/state-transitions.test.js
```

The `atp-clock-v1 jitter=` rows record wall offset, persisted last-update
offset, intensity and valence in billionths, and deadline offset. The
`bounds` rows report the persisted offset after the second probe.

## Local receipts on 2026-12-20

| Crew log suffix | Observation |
| --- | --- |
| `100926-67243`, `100945-67830` | Double decay reproduced on native and WASM |
| `101040-69410`, `101039-69393` | Extended reproduction also failed beyond expiry |
| `101314-72086`, `101407-72785` | All five transition checks passed on each host |
| `101130-70074`, `101159-70743` | Proposed source references and independent check of 69 hashes across 47 IDs |
| `101408-72821`, `101410-72856` | Full lint, GTK checks and workspace Clippy passed |
| `101625-77113` | The native and WASM rows matched. A separate exponential calculation matched both dimensions to billionths. The 69 current source hashes were the only register changes. |
| `101456-73535`, `101817-79241` | 411 native tests and eight desktop command tests passed. CPU/GPU parity requires qualified hardware and was skipped. |
| `101633-77281` | The four private WebKit IPC processes completed at revisions 4, 6, 0 and 6. A mismatched profile was refused. Ordinary debug host exclusion passed. |
| `101833-79697`, `101845-80473` | 81 script tests and the browser gate with 259 Bun tests passed |
| `101919-81531`, `101919-81549`, `101920-81573` | Both completion validators and 33 register checks passed. All 163 requirements remain open at C0. |

For the independent calculation, after release and through the first
eligible recharge the expected intensity is `0.45 × exp(-t / 180000)`
for the largest observed offset `t` in milliseconds. Starting at the
deadline, add `0.2 × exp(-(t - 30000) / 180000)`. Valence uses 0.2 and
0.1 as its corresponding coefficients. This check is specific to the
stimuli and clock sequence above.

The [isolated IPC drill](../../../../../specimen-studio/README.md#L79)
checked existing native text and image feedback and reopens separately.
It used ordinary wall time, with no forced clock jumps. Its production
input record identifies the pre-commit working tree over `0bb7e18`.
The checks do not certify a release package, installed UI or clock
synchronization across machines. The existing Rust symbol stripping,
dependency compatibility and browser route-classification warnings remain.

| Checked input | SHA-256 |
| --- | --- |
| Kernel `engine.rs` | `d8feb6e9e61e57dc7596ad6a70e956ea9b2bec73500c3174eec49ca64eb900c4` |
| `atp-clock-v1.json` | `d817e71c063526a1d5528fc1f43c9f5a47085e9937728f0131c6aa1378ab6bbd` |
| Browser and nested desktop WASM at end of checks | `61891b87eba084e44658dacf891e5528585217d120a9f2ca573e86ba1b0373fd` |
| Execution register | `17095ecfb9b88a08ae542d0b9e4c48c6af04c8bd7456c6ad4c1cc2afae1de0bf` |
