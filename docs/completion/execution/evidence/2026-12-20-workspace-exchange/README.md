# P09 and CH26 row 14 · using an edited network on another device

In browser Studio, open **Neural layers** and choose **Save specimen with
network**. On the receiving device, choose **Load**, select the JSON file
and confirm the specimen and layer count. **Save specimen** still exports
the specimen by itself, leaving the receiving network unchanged.

![Paired download from the Neural layers view](network.png)

The original workflow kept the answer text but changed all 32 brightness
values when the receiving browser had its default decoder. The same-file
test now compares the actual output and its contributor links along with
the saved specimen and decoder.

## File and scope

The [download](../../../../../specimen-studio/lib/specimen/workspace-file.ts)
uses the existing JSON [adapter](../../../../../specimen-studio/native/specimen-kernel/src/import_adapt.rs).
Its envelope consists of `schema: wdbx.native.v2`, `specimen` and
`network`. Use Studio's **Load** file picker for this JSON. The file is a
projection for that dialog. Native archive import, the desktop archive
picker and the full `.wdbxspecimen` format retain their previous contracts.

The file includes notes, history, original patterns, resources, mutation
lineage, settings and the displayed network. The writer projects explicit
top-level specimen and sparse layer fields. It never loads browser
preferences, model files, native assets, tombstones, the agent activity
log or a credential store. Recognized private connection field names cause
a refusal. Notes and other authored text are included as written, so
review their contents before sharing. The file grants no authority,
authenticates no writer and includes no native referenced asset bytes.
The writer checks the kernel's validation rules and 20 MiB import size
limit. Invalid decoder and oversize cases are covered by
[focused tests](../../../../../specimen-studio/tests/workspace-file.test.js).

## What ran

The [offline browser test](../../../../../specimen-studio/tests/workspace-exchange.mjs)
teaches a synthetic harbor response, adds a 48-neuron layer and downloads
both file forms through the UI. Each file is read from the browser
download before closing the source profile. The test verifies the complete
specimen and edited network against the stored pair. It also runs the
source prompt through the actual WASM worker to get a reference answer.

1. An independent profile loads the specimen-only control. The dialog
   says the receiving network remains in place. The prompt text matches
   but the generated brightness array differs.
2. The [native witness](../../../../../specimen-studio/native/specimen-core/examples/workspace_exchange.rs)
   consumes the paired bytes on stdin. A child opens a fresh V2 Store,
   refuses a stale replacement, uses the production import adapter and
   `replace_with_network` to commit revision two, then exits immediately
   without returning success or running Store destructors. The parent
   opens a new writer, compares both saved objects, checks a stale retry
   and computes the answer using the restored network. A default-network
   control must give different visual values.
3. A fresh Chrome profile selects the same downloaded bytes. The test
   aborts the IndexedDB transaction after both real write requests
   succeed, before commit. The user sees an error and a retry action.
   The first cold reopen preserves the original records. An explicit
   retry commits the pair. A second cold reopen restores the complete
   history and network and reproduces the original generated answer.

These are distinct interruption points. The native check covers a lost
reply after a durable commit. The browser check covers an aborted write
before commit. Neither simulates a power cut. The native witness exercises
the Rust adapter, store and engine. The installed desktop UI, native
archive exchange, authenticated canonical ledger, conflict and deletion
qualification and other browser engines remain separate. P09 and CH26
remain open at C0.

## Reproduce

From `specimen-studio/`, use Chrome, the pinned Rust toolchain and WASM
target, Bun and cached dependencies. The paired run builds its native
example with one offline Cargo job and uses disposable profiles. No
preview server, accounts, model downloads or outside services are needed.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=$(mktemp -d ../../.work/codex-wdbx-exchange.XXXXXX)
crew run codex-wdbx-review -- nice -n 12 bun run check
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --exchange --profile "$scratch"
crew run codex-wdbx-review -- nice -n 12 bun tests/persistence.e2e.mjs --interrupt --profile "$scratch"
```

Compare the SHA-256 on the `native-cold-v1` and `workspace-exchange-v1`
lines within one run. Generated IDs and timestamps vary between runs.

## Local results on 2026-12-20

On the initial `d1e371b` build, the control failed the desired parity
check with 32 changed brightness values. The revised test preserves
that control and adds the actual paired workflow. Chrome 159.0.8154.113
ran five offline sessions across three independent profiles. The final
browser suite and native checks used the existing local caches with one
Cargo job at low priority.

| Local crew receipt suffix | Observed result |
| --- | --- |
| `045345-33578` | Specimen-only control reproduced the mismatch |
| `050138-60256` | Same downloaded bytes across native and Chrome, matching contributor links, text and all 32 brightness values |
| `050148-42842` | Prior interrupted import still passed both request boundaries |
| `045841-42986`, `045844-43116` | Studio lint and native checks passed |
| `045901-44162` | 398 native tests passed, one qualified-GPU case skipped |
| `050022-52658`, `050045-55368`, `050051-55846` | 247 Bun tests, build, real worker, Chrome workflows, accessibility and usability checks passed |
| `050202-62126`, `050202-62162`, `050203-62221`, `050204-62102` | 332 reference hashes, completion contracts, execution register and 33 validator tests passed without any register edits |
| `050323-72660` | Replayed the complete workflow with the screenshot after the unrelated teaching notification faded |

In the screenshot replay, both host observations matched SHA-256
`eb09e3f0f9662693277f1cf00772c5129e8770839d3400e7c920aba83ba725c2`.
The browser file was temporary and contained only synthetic test content.
No signed or installed bundle was produced.
