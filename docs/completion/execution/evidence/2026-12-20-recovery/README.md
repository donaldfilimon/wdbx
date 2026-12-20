# Retry guidance and restored graph readability

The [earlier interruption replay](../2026-12-20-interruption/README.md)
established that aborting a paired import kept both prior records intact.
The dialog offered the original Load specimen action but did not explain
that it retries the pending import. The [updated dialog](../../../../../specimen-studio/app/dialogs/dialog-host.tsx)
adds that instruction to the visible error without changing the storage
code or the button's accessible name.

![Import refused with instructions to use Load specimen to retry](retry.png)

The [interruption test](../../../../../specimen-studio/tests/interrupted-import.mjs)
requires the new instruction and actually clicks the enabled action.
It checks the complete specimen and network after aborting at two
different request-success boundaries and after cold browser launches.
A successful retry commits the exact pending pair. The test does not
interrupt the operating system or simulate physical media loss.

## Restored topology

The [original screenshot](../2026-12-20-persistence/restored.png) showed
crowded labels. The old elliptical positioning produced 16 intersecting
pairs of button bounds at the restored desktop size. The first fixed
spacing still truncated eight labels on a narrower 1,440-pixel viewport.

The [topology component](../../../../../specimen-studio/app/panels/topology.tsx)
now uses perimeter slots when 12 to 16 nodes are visible and the canvas
can fit the measured control height and at least 120 pixels per column.
The narrower arrangement uses four columns and six rows. The wider one
uses five columns and five rows. The center remains available for the
orchestrator. Selection, contributor priority, the display limit, control
names, zoom behavior and the compact fallback remain in place.

![Restored Harbor notebook showing West jetty without the neighboring labels obscuring it](restored.png)

The [cold-reopen test](../../../../../specimen-studio/tests/persistence.e2e.mjs)
measures all 16 buttons plus the center marker after selecting West jetty.
For each viewport it waits for the canvas resize, checks every pair for
intersection, checks containment and detects truncated text.

| Viewport width | Measured graph width | Height | Intersections | Truncated labels | Outside graph |
|---:|---:|---:|---:|---:|---:|
| 1,440 | 502.27 | 294 | 0 | 0 | 0 |
| 1,568 | 562 | 294 | 0 | 0 | 0 |
| 1,728 | 636.67 | 294 | 0 | 0 | 0 |

These measurements cover the restored fixture's names and desktop
dimensions at fit zoom. Longer names can still use ellipses. The same
geometric assertion does not cover every compact or zoomed canvas.

## Reproduce

Run from `specimen-studio/` with the pinned Rust toolchain, cached
dependencies, Bun and the installed Chrome channel. The two targeted
checks run offline, create disposable profiles and remove them on exit.
The screenshot paths must be unused. Set `STUDIO_TEST_PROFILE` for the
broader browser suite to use the [same local build](../../../../../specimen-studio/tests/offline-studio.mjs)
and a private receipt directory. Omitting this variable keeps the
existing preview URL and output location.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
scratch=../../.work/codex-wdbx-recovery-review
mkdir -p "$scratch"
run=$(mktemp -d "$scratch/run.XXXXXX")
crew run codex-wdbx-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-review -- nice -n 12 bun run build
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$run" --interrupt --screenshot "$run/retry.png"
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$run" --screenshot "$run/restored.png"
crew run codex-wdbx-review -- nice -n 12 env STUDIO_BROWSER=chrome STUDIO_TEST_PROFILE="$run/ui" bun run test:browser --profile "$run/ui"
```

Historical receipts retain their original source identities. All 163
completion rows stay open at C0. No Rust consumer or permission changed.

## Local checks

On Chrome 159.0.8154.113, the three interrupted-import launches and the
four persistence launches passed. The full Chrome suite passed the core
workflows, axe checks at 390, 768 and 1,440 pixels, component regressions
and seven usability scenarios. Chrome reported no native WebMCP support.
Studio lint and native checks passed. The browser build passed with
239 Bun tests. The native suite passed 387 tests, skipping the test
requiring a qualified GPU. The build retained its existing debug-strip,
future compatibility and route classification warnings.

| File | Observed SHA-256 |
|---|---|
| `app/dialogs/dialog-host.tsx` | `f57bd6e2eb02edada8f660dade012f900d28559be7122b03c24980b2d65c2a8f` |
| `app/panels/topology.tsx` | `4e622c8b457fe670ea175faef3cd48b6a7dda292d7826498d4284cc0f5574403` |
| `restored.png` | `26b5fb6eabe04d7d3cf477e51f491b011b7e0724e67a517afb5606483afe17a0` |
| `retry.png` | `d2a00475162f4af176f9d85a4fa51672275e53be0a7e2076f072b3420f059ee1` |
