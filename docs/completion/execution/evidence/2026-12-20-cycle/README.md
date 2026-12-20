# S16 and S28 local replay proposal

The native Rust command dispatcher and the release WebAssembly command
export produced the same [nine observed rows](proposal-v1.json) on the
recorded Mac. The two hosts use the same Rust kernel. This comparison
covers selected behavioral outputs. It leaves full-state equality,
independent implementations, user-interface behavior, performance and
release approval outside the claim.

**Status remains proposed.** S16 and S28 remain open at C0 with qualification
unknown. No status, review, requirement, catalog or historical evidence was
changed. A second technical reviewer in this session read the verifier,
checked the three original focused logs, reran the two hosts and observed
eight additional negative controls fail closed. That review does not grant
independent release approval. A separate reviewer still needs to evaluate
the evidence schema, verifier, case coverage and raw results, record their
identity, scope and findings, and adjudicate the applicable evidence profile.

## What matched

Both hosts read the same [versioned fixture](../../../../../specimen-studio/conformance/cycle-parity-v1.json)
and starter document. The [native test](../../../../../specimen-studio/native/specimen-wasm/tests/cycle_parity.rs)
uses `dispatch::reply` with `FixedHost`. The [WASM test](../../../../../specimen-studio/tests/cycle-parity.test.js)
runs the release `call` export under Bun with a fixed clock and matching
identity sequence. Both validate the inputs and repeat each scenario twice.
Each host must first meet the fixture's hand-authored expectation. The
verifier compares the emitted compact JSON arrays byte for byte.

| Case | Compared columns in each row | Positive, boundary and negative observations |
|---|---|---|
| S16 | Resource order, selected references, complete reply text, contributors | Both support keys contributed with either input order. Removing the activator or vote key removed only its contribution. A same-address decoy alone yielded both fallback messages and no supporting reference. |
| S28 | Hard attachment flag, feedback seed, next strength, subsequent jitter present, repeated-feedback error code | Both hard and soft links survived. Seed 1 reduced the sensor from ten to nine and jitter returned. Seed 42 kept strength at ten and jitter at zero. Repeated feedback was refused with the expected message and `Invalid` code. |

The earlier kernel-only S28 miss used a seed above the public settings
limit. This pair instead uses a two-clause input with two actual contributors.
The peer receives the first feedback draw and the sensor receives the
second. Both seeds pass the normal settings validation. The tests check the
peer, vote order and complete unchanged attachment independently of the
recorded rows. They compare the presence of jitter, not its magnitude.

## Replay

Use the WDBX root, Python 3.11 or newer, local rustup tools and the
recorded Bun toolchain. No dependency installation or store is required.
The checker expects the reviewed test commit even when the evidence commit
is checked out. Each mode is separate.

```sh
review=docs/completion/execution/evidence/2026-12-20-cycle/verify.py
source_revision=87fe0ac7cd69f5fb5b8433ba238b1a381e939969
export PYTHONDONTWRITEBYTECODE=1
crew run codex-wdbx-review -- nice -n 12 python3 "$review" "$source_revision"
crew run codex-wdbx-review -- nice -n 12 python3 "$review" "$source_revision" --runs ../.work/runs
crew run codex-wdbx-review -- nice -n 12 python3 "$review" "$source_revision" --replay
crew run codex-wdbx-review -- nice -n 12 python3 -m unittest discover -s tools/tests -p test_cycle_review.py
```

- The default checks the exact source tree, 134 recorded inputs, fixture
  expectations and frozen register. The source fingerprint covers complete
  tracked specimen-wasm, specimen-kernel and abi-compute directories,
  build scripts, manifests, lockfiles, Cargo configuration and host inputs.
  It uses the sorted repository-relative path and file SHA-256 for each
  entry. Only this proposal and its verifier test are permitted on top.
  This mode makes no run or environment assertion.
- `--runs` requires the three original local logs and the same build
  artifacts. The individual log hashes cover all bytes. Logs are external
  to Git. The routine desktop build may replace Studio's copied WASM with
  a different build. The checker reports that discrepancy.
- `--replay` runs the pinned native test, the Studio release WASM build and
  the Bun test in order. This uses the offline Cargo cache and Studio's
  existing build target. It updates Studio's ignored WASM copy. It does
  not modify the proposal, reference values or original receipts.
- Both run modes require the recorded compiler, platform, Bun version and
  exact binary hashes. A different environment or binary is an explicit
  mismatch, even when behavior might agree. Only the observation rows enter
  the behavioral comparison. Build locations and elapsed times are excluded.
  A historical hash cannot independently establish who operated a machine.

## Verification scope

On the tested source, `bun run test:native` passed 384 tests with the
qualified-GPU case skipped. `bun run check` passed 233 Bun tests and the
browser build. Both `bun run lint` and `bun run check:native` passed.
The local build reported debug-stripping warnings from rust-objcopy,
a future compatibility notice for block 0.1.6 and uncertain static route
classification. The focused receipt set covers the paired tests separately
from those routine gates.

The [verifier controls](../../../../../tools/tests/test_cycle_review.py)
exercise missing and duplicate observations, wrong suites, skipped tests,
a shared wrong output, changes to transitive inputs, unsupported versions,
unexpected approvals, receipt drift and binary or environment mismatches.
Those parser fixtures are isolated from the recorded observations.
