# Studio visual support, voting and transient pooling

## The user-visible defect

On `5a4554a`, a generated red image learned under the name `hello` gained a
point of strength when the user rewarded the *text* greeting. The image
had supplied a matching resource. Only Greeting emitted a vote. This
violated the distinction between support and voting in
[§18.1–18.2](../../../../../specimen-studio/public/WDBX-Specimen-Architecture-Specification.md#L997).

| Native command sequence at feedback seed 1 | Emitted votes | Green contributors | Image strength | Next seed |
| --- | ---: | ---: | --- | ---: |
| Text `hello`, then `/right green` before correction | 1 | 2 | 5 → 6 | 469849415 |
| Same sequence after correction | 1 | 1 | 5 → 5 | 1082269761 |
| Actual image recognition, then `/right green` after correction | 1 | 1 | 5 → 6 | 1082269761 |

The [desktop test](../../../../../specimen-studio/src-tauri/src/visual_support.rs#L59)
uses the ordinary native `analyze`, `learnVisual`, `run`, `edit` and
`runVisual` commands, each with a private Store. The
[test client](../../../../../specimen-studio/tests/visual-support.mjs)
generates PNG bytes in memory. It uses the same WASM command parser and
application function as the [composer](../../../../../specimen-studio/app/state/use-studio.ts#L493).
Both text and image feedback were checked again after closing the writer
and reopening the Store.

In this [composition loop](../../../../../specimen-studio/native/specimen-kernel/src/engine.rs#L836)
each new segment has a single source vote. Only the node that emitted
that vote goes into the contributor list. The resource references remain
on the vote, including the image source. Genuine image votes still count.
This changes new answers. Existing saved contributor maps are left intact,
including any extra credit recorded by an older version. No past strength,
seed or history entry is recalculated.

The [browser-side test](../../../../../specimen-studio/tests/visual-support.test.js)
also covers an imported dictionary resource retaining a `nodeRef` field.
It exercises both an unmarked starter and a fresh `coin-v2` starter, a
paired export/import, duplicate refusal, and a synthetic pre-fix history
entry followed by a fresh answer. The regular memory editor does not
produce this extra field. The native `imaginarium` subsystem remains
outside the browser file importer's
[registered subsystem list](../../../../../specimen-studio/native/specimen-kernel/src/mutate.rs#L19).

## Transient image contribution

For [S22](../../../studio-acceptance-v1.json#L112) and
[CH26.16](../2026-12-20-ch26/README.md#L191) the command harness asked
`imagine ruby cobalt` with six initial stores. It repeated the cycle after
a cold Store reopen, checking the current seed and ATP inputs each time.

| Learned images | Visual ingredients selected | First-cycle observation |
| --- | ---: | --- |
| None | 0 | Baseline |
| Unrelated orchid | 0 | Identical to baseline |
| Ruby alone | 1 | Different from cobalt alone |
| Cobalt alone | 1 | Different from ruby alone |
| Ruby then cobalt | 2 | Different from either single image |
| Cobalt then ruby | 2 | Identical to the previous pair |

The [pooling check](../../../../../specimen-studio/src-tauri/src/visual_support.rs#L146)
derives the expected 80-value histograms from solid red and blue pixels.
They occupy bins 48 and 3, with no foreground cells. The starter also
retrieves the action's `&current_input` sigil. Its description contributes
to the text encoding. Only the images enter the visual average. A control
omits each selected image vector in turn while retaining the same labels,
denominator, seed and input text. Every omission changed the output.

All 32 brightness values matched at the f32 bit level on each of the
12 native cycles and each matching WASM cycle. The calculation independently
checks pooling and shares the production text encoder and CPU decoder.
The WASM cycle accepted the same in-memory native specimen. It did not
load that specimen through a browser file picker.

The persisted decoder, visual descriptors, artifacts, tombstones and
native IDs retained their serialized bytes. Nodes, resources, attachments,
mutations and proposals remained equal. Two history entries survived.
Cycle bookkeeping, timestamps, ATP and seed progression remain permitted.
A separate native check shortened an 80-value descriptor to 79. Learning
returned `MalformedSave` and reopening retained the original snapshot.
The analyzer had already stored the source asset. This makes no deletion
claim.

## Scope and replay

This is local command-level evidence. Installed desktop transport, OCR,
accelerators, general image quality, statistical efficacy and independent
release approval remain outside the checks. S16 and CH26 remain local
gaps and S22 remains a candidate. All 163 requirements remain open at C0.
Only the 69 live `engine.rs` digest entries across 47 IDs changed in the
register. The original packets and scoring fixtures retain their own
historical identities.

| Live input | SHA-256 at this check |
| --- | --- |
| `engine.rs` | `5290448416fa252cb4461973d0b162f4c97eafd926bbbc36be09b06505d02120` |
| `register-v1.json` | `497331dcd3f8085f357a3fda82989cf5dcc1a2f3991d14fd816b33ff376d40f3` |
| Desktop nested WASM build | `56da7f3ba350c7a3b5809c03e67b78be88fbb6006c831abbd2559c463e540b5f` |
| Browser release WASM build | `9dad64026771c524246eb49ab8d048717b1fbc5578b662f09927b5139727669d` |

Run from `specimen-studio/` with the pinned toolchain, cached dependencies
and previously staged desktop helper binaries. Set `TAG` to a private
coordination tag and `PROFILE` to a disposable empty directory. Run each
command separately so the two S27 receipts can be compared.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
visual_check() {
  crew run "$TAG" -- nice -n 15 sh -euc '
    test "$1" = --profile && test -d "$2" || exit 1
    export TMPDIR="$2" WDBX_STUDIO_TEST_DATA="$2"
    shift 2
    exec "$@" </dev/null
  ' visual-check --profile "$PROFILE" "$@"
}
visual_check bun run build:wasm
visual_check sh scripts/pinned-cargo.sh test --offline --locked -p wdbx-studio-desktop visual_support -- --nocapture --test-threads=1
visual_check bun test tests/visual-support.test.js tests/feedback-rule.test.js tests/feedback-spans.test.js tests/support-context.test.js
visual_check sh scripts/pinned-cargo.sh test --offline --locked -p specimen-core --test feedback_spans -- --nocapture --test-threads=1
# Use the previous two raw crew log paths as WASM_LOG and NATIVE_LOG.
visual_check python3 scripts/verify-feedback-spans.py --native "$NATIVE_LOG" --wasm "$WASM_LOG" --profile "$PROFILE/s27-proof"
```

## Local receipts on 2026-12-20

| Crew log suffix | Observation |
| --- | --- |
| `092721-76029`, `092848-78130` | Original failures in the native learned-image and WASM imported-dictionary cases |
| `093025-79401`, `092945-78900` | Corrected ordinary text and true image votes, and browser import |
| `093152-80971`, `093208-81498` | Initial expectation omitted the sigil. The starter-only probe identified the text ingredient. |
| `093223-81733` | Three desktop tests passed including six pools, the cold checks, and the malformed descriptor refusal |
| `093323-82858`, `093511-86177`, `093545-93981` | Seven WASM tests and the native repeated-span regression. The S27 verifier matched 80 rows, 144 voter trials and 240 refusals per host. |
| `092924-78584`, `093031-79518` | Proposed pointers and separate technical check of the exact 47 inspected and 22 implementation references |
| `093431-84574`, `093432-84611`, `093433-84707` | Both completion validators and all 33 register tests passed |
| `093336-83193`, `093339-83221` | Full lint and the GTK plus workspace Clippy gate passed |
| `093546-94283`, `093733-1864` | Native suite passed 409 tests with one hardware-dependent GPU skip. Browser gate passed 257 tests and completed the build. |
| `093801-2646` | The separate WDBX substrate gate `bash tools/check.sh` passed 96 Python and 1,254 Rust checks including doc tests. |

The native toolchain's debug stripping and dependency compatibility warnings,
the browser route-classification warning and the substrate's existing lint
warnings remain. The observed versions were Rust 1.99.1 and Bun
`1.4.6-canary.1` on macOS arm64.
