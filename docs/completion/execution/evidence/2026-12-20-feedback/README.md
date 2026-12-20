# Counting actual feedback changes

At `df3d6d4`, a positive draw on a contributor already at maximum strength
reported a change in both the command reply and the activity log. The
[feedback implementation](../../../../../specimen-studio/native/specimen-kernel/src/mutate.rs#L502)
now compares the clamped value with the previous strength. A contributor at
the cap still consumes its draw. The event still records the feedback and
prevents a second attempt on that answer.

## Measured results

The first four cases used the starter's `2+2` answer. The other three used
`hello; 2+2` with Greeting at maximum strength and Calculate at six. Each
row started from a fresh answer with the indicated feedback seed. The same
inputs before and after the correction yielded identical strengths and next
seeds. The reported number changed in three cases.

| Command | Seed | Strengths before | Strengths after | Old count | New count | Next seed |
| --- | ---: | --- | --- | ---: | ---: | ---: |
| /right | 1 | 10 | 10 | 1 | 0 | 1082269761 |
| /right | 1 | 9 | 10 | 1 | 1 | 1082269761 |
| /wrong | 1 | 10 | 9 | 1 | 1 | 1082269761 |
| /wrong | 1 | 1 | Removed at zero | 1 | 1 | 1082269761 |
| /right | 1 | 10, 6 | 10, 7 | 2 | 1 | 469849415 |
| /right | 42 | 10, 6 | 10, 6 | 1 | 0 | 2550967741 |
| /wrong | 42 | 10, 6 | 9, 6 | 1 | 1 | 2550967741 |

The [native command test](../../../../../specimen-studio/native/specimen-core/tests/feedback_counts.rs)
checks the reply, stored activity, seed and contributor after reopening.
It retries the same command and reopens again to check the unchanged revision.
The [WASM test](../../../../../specimen-studio/tests/feedback-count.test.js)
uses the command parser and checks a capped first contributor, both outcomes
for the second draw and rejection of feedback in the opposite direction.

To repeat the focused tests from `specimen-studio/`, use a new private
temporary directory and the pinned offline tools.

```sh
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1
export TMPDIR="$PROFILE" WDBX_STUDIO_TEST_DATA="$PROFILE"
crew run "$TAG" -- nice -n 15 sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test feedback_counts -- --nocapture --test-threads=1
crew run "$TAG" -- nice -n 15 bun run build:wasm
crew run "$TAG" -- nice -n 15 bun test tests/feedback-count.test.js tests/cycle-parity.test.js
```

In offline headless Chrome, load a synthetic starter JSON with Calculate
at ten, run `2+2`, then enter `/right` in the activity dock. The console
reply and saved event should report zero of one. Try `/wrong` on the same
answer and expect a refusal. Reopen the profile and compare both IndexedDB
records. Repeat with Calculate at nine and expect one of one. All four
launches used the rebuilt WASM and restored the exact stored pair.

## Local evidence on 2026-12-20

| Crew logs | Observation |
| --- | --- |
| `071016-94886`, `071203-98908`, `071204-98917` | Original cap probe, two-contributor WASM test and native test failed on the reported count. |
| `071125-98073`, `071255-1688`, `071432-5172` | Before, after and measured seven-case comparison. |
| `071215-99259`, `071238-1188`, `071515-6644` | Native reopen, WASM and existing S16/S28 parity tests, and focused Clippy passed. |
| `071432-5187` | Console reply, saved event, opposite feedback and cold browser reopen passed. |
| `071310-2078`, `071408-4146` | Native gate passed 401 tests and skipped one GPU check. Browser gate passed 251 tests and built. |
| `071422-4731`, `071451-5807` | Independent comparison and application of 42 inspected and 17 implementation SHA-256 references for the single current source. |
| `071451-5847`, `071451-5851`, `071452-5873` | Both completion checks and 33 register verifier tests passed. |

The current register SHA-256 is
`ce723237c427d69afb5acad57bf2fff1a3e26bf31d4c7ed4177b130d9588ab71`.
All 163 requirements remain open at C0. This checks one part of
[CH26 item 4](../2026-12-20-ch26/README.md#4-strength-right-wrong-zero-strength-removal-crystallization).
The draw algorithm and contributor order are unchanged. These examples do
not establish statistical independence or broader crystallization behavior.
Earlier archives and receipts retain their original source identities.
The native symbol-stripping and future compatibility warnings and the
browser route-classification warning remain.
