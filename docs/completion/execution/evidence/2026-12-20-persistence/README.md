# Studio browser persistence after a cold restart

The [Playwright test](../../../../../specimen-studio/tests/persistence.e2e.mjs)
opens the built Studio home page in four successive Chrome processes.
It closes the persistent context after each phase and reuses the same
disposable profile for three of those launches. All changes go through
the rendered application. The existing [workspace reader](../../../../../specimen-studio/tests/stored-workspace.mjs)
checks IndexedDB's active specimen and network in one read-only
transaction. No preloaded browser state or database write is injected.

The application sources are unchanged from
`4bb68f4ec57793fac40ea3652e39e931218f1acb`. No new data is retained by
the application. This expands local coverage beyond the earlier
[worker test](../2026-12-20-worker/README.md). The historical receipts,
register and all 163 C0 statuses remain unchanged.

![Cold launch showing the stored result, contributing node and saved workspace](restored.png)

## Observed workflow

| Launch | Profile | Action and checked result |
|---|---|---|
| 1 | A | Started with Specimen 001, 15 nodes and an empty history. Saved Harbor notebook with vote threshold 70. Taught West jetty the pattern “harbor beacon” and ran it. The answer “Two amber lights above the west jetty.” was attributed to that node. Both the visible save state and the committed record were checked before closing Chrome. |
| 2 | A | Confirmed the name, answer, settings and complete stored records after restart. The inspector showed the contributing pattern and action. Submitted a draft rename with initial strength 91 above maximum 12. Studio refused it. Dismissing the error and choosing Discard changes restored the original field values. IndexedDB matched the saved records after both actions. |
| 3 | B | A fresh profile on the same origin contained the 15 starter nodes and zero history entries. It lacked West jetty, the earlier result and the threshold edit. The same prompt was unmatched and earned no votes. Neither stored record contained the taught answer. |
| 4 | A | Both records matched the state from launch 1, including the original history entry. Running the prompt again produced the same answer from the same contributor. The new cycle had a distinct ID and the old entry was intact. |

The screenshot comes from launch 2 after opening the restored node
inspector, before submitting the invalid draft. A fresh Studio profile
intentionally includes the starter collection. Profile independence
here covers the synthetic answer, learned node, settings and history.

## Reproduce offline

From `specimen-studio/`, use the pinned Rust toolchain with WASM support,
Bun, installed dependencies and the local Chrome channel. If the current
production bundle already matches the source, skip the two build steps.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true
scratch=../../.work/codex-wdbx-persistence-check
mkdir -p "$scratch"
crew run codex-wdbx-persistence-check -- nice -n 12 bun run build:wasm
crew run codex-wdbx-persistence-check -- nice -n 12 bun run build
crew run codex-wdbx-persistence-check -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$scratch" --screenshot "$scratch/reopened-$(date +%s).png"
```

The test creates both profiles under a new temporary child of
`--profile` and removes that child on exit. The optional `--screenshot`
path must be unused. The test writes the image only when all four
launches pass. The console records each completed phase.

Playwright runs Chrome headlessly in offline mode. Requests to the
test origin use the real generated server entry point in process and
compiled static assets. No preview port is opened. Each launch checks
the loaded WASM asset against the local release bytes. Running a prompt
also requires a real kernel worker. Unrecognized requests, runtime
errors and console errors fail the check.

These observations cover a normal close after the application reported
a committed save. Forced process loss during a write, quota exhaustion,
multi-tab conflicts, other browser engines, the desktop application and
release qualification remain outside this replay.

## Replay identity

The local replay passed once on the existing build and again after
the Studio gate rebuilt it. The final four launches ran on headless
Chrome 159.0.8154.113. Both builds used the same worker and WASM bytes.
The Studio chunk names differed. The following SHA-256 values identify
the final run.

| Artifact | SHA-256 |
|---|---|
| `studio--ZVWQ-es.js` | `5cbfe85cd64ddbb87cc72b4ab7868294fee4fda8bf8145561bf4df577b372c28` |
| `kernel-worker-BxeoyPpm.js` | `ac98339512615f78e286c202a5be0805d6bcf61af0ebc242972e5c26ee42da75` |
| `specimen_wasm.ygglLYkr.wasm` | `297aad4e6c0bf635ef19bf888648beddf222094ab6af39ee990545f15a8c8990` |
| `tests/persistence.e2e.mjs` | `11d8b49f6011ea044a4f1af520eceb959e86570777ba3cf9d6d3eea5196cece6` |
| `restored.png` | `624bf62a72e2e28995805a7d825742004786c41790fa1cade813ddf430853fb7` |
