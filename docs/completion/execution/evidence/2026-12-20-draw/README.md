# Versioned Studio feedback trials

[Section 18.2](../../../../../specimen-studio/public/WDBX-Specimen-Architecture-Specification.md#182-whole-answer-and-targeted-feedback)
requires a stochastic trial for each distinct contributor selected by
`/right` or `/wrong`, including a targeted color. It leaves the exact
probability unspecified. This check exercises that behavior in CH26 item 4
and the repeated contributor in S27. S28 retains its existing evidence
for loss of node crystallization and unchanged attachment mode.

## Why the first draw always succeeded

The settings validator accepts whole seeds from 1 through 4,294,967,295.
The first [shared xorshift draw](../../../../../specimen-studio/native/specimen-kernel/src/neural.rs#L34)
from such a seed uses at most 62 bits after left shifts of 13 and 17.
Its sample is below 0.25. The legacy feedback check compares the sample
with 0.5. The first eligible contributor always passes, including when a
single contributor is selected. A clamp at maximum strength can hide that
fact. The earlier [S28 miss](../2026-12-20-cycle/README.md) used the second
draw. This analysis concerns the normal seed range. A synthetic kernel
caller can supply a wider value outside that range.

New starters and freshly generated prose and pattern specimens declare
`feedbackRule` as `coin-v2`. The [feedback rule](../../../../../specimen-studio/native/specimen-kernel/src/mutate/feedback_rule.rs)
reads bit 31 of the word already advanced for this contributor. A clear
bit means success. The same bounded seed is stored after the last contributor.
The shared generator, trial order, strength increment, decrement and clamp
are unchanged. Later outcomes can follow different strength histories.

An absent marker preserves the original behavior for every answer in
that specimen, including answers produced after reloading it. The
[paired download](../../../../../specimen-studio/lib/specimen/workspace-file.ts)
passes through the marker without filling in missing values. A plain file,
an existing schema-less specimen and a native archive are also tested.
Unknown explicit rules fail validation and feedback before a change. Older
Studio binaries cannot be relied upon to honor the new marker. There is
no change to the native envelope or migration of earlier files.

## Direct evidence

The [inputs and expected values](../../../../../specimen-studio/conformance/feedback-draw-v2.json)
use ten deliberately selected seeds, including both endpoints, the default
and values on either side of 2³¹. The [native command test](../../../../../specimen-studio/native/specimen-core/tests/feedback_rule.rs)
and [WASM client test](../../../../../specimen-studio/tests/feedback-rule.test.js)
exercise both signs and each prompt under both rules.

| Prompt | Trials per command | First hits before and after | Second hits before and after |
| --- | ---: | ---: | ---: |
| `2+2` | 1 | 20 → 6 | — |
| `hello; 2+2` | 2 | 20 → 6 | 16 → 12 |
| `2+2; hello` | 2 | 20 → 6 | 16 → 12 |

Each prompt has twenty commands across the two signs. All sixty sequences
kept the expected next seed. For two participants the new results include
both, neither, only the first and only the second. These are deterministic
examples. They do not estimate the general probability of a hit or establish
statistical independence.

The prompt `2+2; hello; 3+4; 5+6; 7+8; 9+0; 4+2` produces two green
segments from Calculate. At seed 2, `/right green` moved the old specimen
from six to seven and left the new one at six. Both advanced to 2164539522.
At seed 1 both advanced once to 1082269761 and moved from six to seven.
Neither changed Greeting. Repeating the same selection or targeting the
overlapping amber segment was refused. The native run used paired JSON,
a portable archive and a fresh store followed by cold reopen.

A separate check opened an actual unmarked starter and paired answer from
the pre-change WASM at `6deb32a`. The new reader reproduced the saved
feedback and a fresh answer on the old specimen. The old synthetic paired
file SHA-256 was `9cf6aa9686810c1c9526d501c734558be27141759f85672d01cc3f527f311f5e`.
The older conformance starter predates native pattern IDs. Tests open it
with the existing identifier repair before comparing subsequent saves.

## Reproduction

From `specimen-studio/` use the pinned toolchain, a private coordination
tag and a fresh temporary profile. The fixture requires no network service,
credentials, installed application or user data.

```sh
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1
export TMPDIR="$PROFILE" WDBX_STUDIO_TEST_DATA="$PROFILE"
crew run "$TAG" -- nice -n 15 sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test feedback_rule --test feedback_counts -- --nocapture --test-threads=1
crew run "$TAG" -- nice -n 15 bun run build:wasm
crew run "$TAG" -- nice -n 15 bun test tests/feedback-rule.test.js tests/feedback-count.test.js tests/cycle-parity.test.js tests/workspace-file.test.js
```

In six offline Chrome launches, the built Studio UI loaded an old and a
new paired file with the repeated green answer at seed 2. For each file,
a future marker was refused without changing either IndexedDB record.
Plain and paired downloads matched the input. The paired download was
loaded into a fresh profile. Entering `/right green` in the activity dock
showed the expected count. After a cold reopen the exact pair matched
and `/wrong amber` was refused because the same node had already received
feedback. The loaded browser WASM matched the current kernel bytes.

## Local crew logs on 2026-12-20

| Receipt | Observation |
| --- | --- |
| `073049-38724`, `073241-42072` | Original 60 first draws all succeeded. Reference calculation compared both bit projections on the same state transitions. |
| `073541-46738` | Pre-change WASM lacked the marker and refusal. The old fixture's normal identifier repair was also visible. |
| `073955-50972`, `074030-51407` | The first new native table had two transcription errors for legacy second draws. Restoring both measured values from the pre-change log made the focused checks pass. |
| `074034-51428`, `074049-51621`, `074056-51708` | WASM rebuild, ten focused Bun tests including the prior S16/S28 projections, and focused Clippy passed. |
| `073954-50937`, `074054-51651` | Old paired-file creation and current reader replay. |
| `074055-51666`, `074055-51691` | New outcomes and comparison of all 60 sequences. |
| `073811-49655`, `073857-50251` | Independent derivation and application of 128 current SHA-256 changes across 55 IDs, covering 69 engine and 59 mutation references. |
| `074207-53450` | Six offline Chrome launches and the cold checks above. |
| `074057-51725`, `074111-51999` | 255 Bun tests and 404 native tests passed. One GPU test was skipped. |
| `074221-53627`, `074222-53630`, `074222-53661` | Both completion validators and 33 register verifier tests passed. |

The register SHA-256 is `1ff84bc1d5857e9262902beea6ca1d2e4446460d69994c1633aaf0ab7c0039aa`.
All 163 requirements remain open at C0. Archived evidence, prior golden
files and previous Mac packages retain their original behavior and identities.
The native symbol-stripping and future-compatibility warnings and browser
route-classification warning remain. This is local evidence only. Native window, model and physical GPU behavior
remain outside this check.
