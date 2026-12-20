# S18 scoring work and side-resource visits

The original [S18 observation](../2026-12-20-trace-idle/README.md) called
the Deep scan count a comparison count. That field counts jobs visited
during voting, including those skipped for negation. It omits earlier
search work. In particular, the old four-resource and 1,024-resource
examples each visited one voting job and called the text scorer twice.
Earlier packets retain their original text, revisions and byte identities.
This measurement corrects the interpretation for the listed examples.

## What changed

The [text-v2 engine](../../../../../specimen-studio/native/specimen-kernel/src/engine.rs)
now keeps a score per candidate index for the duration of search. Native
workers can evaluate different indices concurrently. Each survivor moves
with its score into the voting queue. Modulation, jitter, inhibition,
thresholding and vote selection still occur at voting time. Newly attached
jobs have their own remainder input, so their first score is computed in
voting unless negation skips them. The cache stays local to one cycle.
The solution adds per-candidate storage and atomic counter operations.
No latency, memory or throughput improvement was measured.

The live Deep scan step carries `scoringV1`. The counters increment at
the actual call to `language::score` or the supplied visual-score lookup.
`searchText` counts calls before eligibility is known. `votingText` counts
calls after search. `suppliedVisual` counts uses of supplied evidence.
`survivors` counts initial eligible jobs, `attachedJobs` counts extra visits
and `negationSkips` counts visits skipped before voting. The original
`count` remains voting jobs visited. Compose's `resourceCandidates` is
still post-index visits. None of these counters measures index construction,
tokenization outside the score call, binding, action composition, separate
maintenance or total elapsed work.

The persisted v1 record keeps its original count and legacy detail string
byte-for-byte for compatibility. Raw exports can still contain the old
wording. The [trace view](../../../../../specimen-studio/app/panels/topology.tsx)
and [phase timeline](../../../../../specimen-studio/lib/specimen/insights.ts)
identify the exact legacy wording and explain that stored scores are
unavailable. Custom details remain intact. Live observations are never
reconstructed from the saved count.

## Paired measurements

[The fixture](../../../../../specimen-studio/conformance/score-work-v1.json)
drives both [native worker search](../../../../../specimen-studio/native/specimen-core/tests/score_work.rs)
and [the in-process release WASM client](../../../../../specimen-studio/tests/score-work.test.js).
Both hosts agreed on every row of [the recorded observations](observations.json)
before and after the correction. The search column applies to both runs.
Only the voting score column changed. All values are counts per host.

| Case | Search scores | Old voting scores | New voting scores | Jobs visited | Negation skips | Resource visits | Final votes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Exact, no resources | 1 | 1 | 0 | 1 | 0 | 0 | 1 |
| Four side resources | 1 | 1 | 0 | 1 | 0 | 6 | 1 |
| 1,024 side resources | 1 | 1 | 0 | 1 | 0 | 6 | 1 |
| No candidate | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Rejected in search | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| Three candidates, one survivor | 3 | 1 | 0 | 1 | 0 | 0 | 1 |
| Rejected by final threshold | 1 | 1 | 0 | 1 | 0 | 0 | 0 |
| Negated candidate | 1 | 0 | 0 | 1 | 1 | 0 | 0 |
| Attached match | 1 | 2 | 1 | 2 | 0 | 0 | 2 |
| Attached miss | 1 | 2 | 1 | 2 | 0 | 0 | 1 |
| Negated attachment | 1 | 1 | 0 | 2 | 1 | 0 | 1 |
| Total | 12 | 10 | 2 | 12 | 2 | 12 | 8 |

The reduction was 22 to 14 text-score calls across these eleven cases.
A separate native-only control supplied one visual score and observed
zero text calls, one supplied-score use and one vote with base 90. The
native interruption test cancels at the first two-of-three checkpoint
and rejects any completed scoring trace. WASM pre-cancellation emits no
trace and leaves the input unchanged. Browser checks separately exercise
live worker output and the restored trace label after reload.

## Reproduce

From `specimen-studio/`, use Rust 1.99.1 with the WASM target, Bun, the
existing offline dependencies and Chrome for the browser suites. Use a
private scratch directory. Run serially.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=../../.work/codex-wdbx-s18-review
mkdir -p "$scratch"
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test score_work -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-review -- nice -n 12 bun test tests/score-work.test.js
crew run codex-wdbx-review -- nice -n 12 bun run build
crew run codex-wdbx-review -- nice -n 12 bun tests/worker-transport.e2e.mjs --profile "$scratch"
crew run codex-wdbx-review -- nice -n 12 env STUDIO_BROWSER=chrome STUDIO_TEST_PROFILE="$scratch/ui" bun run test:browser --profile "$scratch/ui"
```

Compare the JSON printed after each `score-work-v1` case name. The
baseline used `73bbc76801636477ba9f01fb50a83ba83a2bea99` with counters
added before changing the scoring path. Its two failing test receipts
are expected because they asserted the corrected counts. That intermediate
instrumented state was never a separate commit. Its digest and observations
are retained for audit. The commands above reproduce the corrected runs.

## Reference review

Only the [69 current engine digests](reference-delta.json) in 47 rows
were refreshed after source review. Those are 22 implementation references
and 47 inspected references. All paths, review states, blockers, counts,
historical evidence and the 163 open C0 statuses were preserved. The
[read-only check](check_sources.py) verifies all 332 historical row inputs
at the parent revision, the original 134-input cycle manifest and the
35 paths shared by the two historical sixteen-gap revisions. It also
checks the exact current pointer delta and paired observations. This
source check does not replace independent qualification.

From the WDBX root, run the following. Append `--runs ../.work/runs` to the
first command on the recording machine to validate all four local receipts
and each measured row against their original run logs.

```sh
crew run codex-wdbx-review -- nice -n 12 python3 docs/completion/execution/evidence/2026-12-20-s18/check_sources.py
crew run codex-wdbx-review -- nice -n 12 python3 tools/check_completion.py
crew run codex-wdbx-review -- nice -n 12 python3 tools/check_completion_execution.py
```

## Local gate observations

On Chrome 159.0.8154.113, the local release-mode WASM asset
had SHA-256 `41daad71a4cf8c6720e0e1bf8bd1ea6ef27306899abd23e5db0191b8038ecf30`.
The worker transport and core browser workflows passed, including
the trace after reload. The component checks, accessibility checks at
three viewport widths and seven usability scenarios passed. Native
checks and lint passed, with 390 native tests passing and one qualified
GPU test skipped. Both desktop invocation replay tests and all 241 Bun
tests passed. The build retained existing debug-strip, future
compatibility and static route classification warnings.
