# Interrupted Studio imports

The [interrupted import check](../../../../../specimen-studio/tests/interrupted-import.mjs)
uses the [offline browser harness](../../../../../specimen-studio/tests/persistence.e2e.mjs)
to exercise the rendered Load specimen dialog over the Studio application
from `5d4592b578e3c77c180a30a1153580cf39aa57d5`. The previous
[cold persistence receipt](../2026-12-20-persistence/README.md) retains
its original test and screenshot identities.

## Reproduce

From `specimen-studio/`, use a current build, locally cached dependencies,
Bun and the installed Chrome channel. The optional screenshot path must
be unused. Chrome runs headlessly and offline. A disposable profile is
created inside the supplied directory and removed on exit.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true
scratch=../../.work/codex-wdbx-interruption-review
mkdir -p "$scratch"
crew run codex-wdbx-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-review -- nice -n 12 bun run build
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$scratch" --interrupt --screenshot "$scratch/refused-$(date +%s).png"
```

## What was observed

Each import uses the product file picker and a synthetic JSON file.
Garden has one pattern and a two-layer network. Coast has nine patterns
and a three-layer network. These are derived, untrained networks. Both
workspace records are populated before introducing the interruption.

| Cold launch | Controlled event | Observed result |
|---|---|---|
| 1 | Import Garden, then abort Coast on the network request's success event after the specimen request also succeeded. | The dialog showed a storage error. Load specimen stayed visible and enabled. Both stored records still matched Garden in full. |
| 2 | Verify Garden on disk, choose Coast again and abort as soon as the specimen request succeeds. | Both puts had been issued in the same transaction. Only the first succeeded. Both Garden records remained intact. Clicking Load specimen again committed the exact pending Coast records without reopening the dialog. |
| 3 | Reopen the same profile after the explicit retry. | The full Coast specimen and network matched the committed records from launch 2. |

![Storage error and available Load specimen action after both requests succeeded](refused.png)

The [production storage function](../../../../../specimen-studio/lib/specimen/storage.ts)
uses a single IndexedDB transaction and waits for completion. A test-only
wrapper forwards the original puts unchanged, records their keys and
values, and restores the original method once the network put is queued.
It invokes the real transaction's abort method from the chosen request's
success handler. Both success sequences and the abort event are checked.
Only the test page is instrumented. No product hook is installed.

The original replay used Chrome 159.0.8154.113. The screenshot SHA-256 is
`860e91ab6fc39ef51658478b7c12afd163ecff2d1ff01037a7594fc395a26c87`.
These are controlled transaction aborts. Physical power loss, abrupt
process termination, storage exhaustion, competing tabs and other browser
engines remain untested. No C0 status or consumed Rust input changed.
