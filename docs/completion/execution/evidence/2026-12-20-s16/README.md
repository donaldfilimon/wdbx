# S16 linked support and emitted answers

An explicit lookup returned only the requested values, even when an unrelated
dictionary record was linked to the voting node. Generic recall deliberately
included that record. The Studio [retrieval rules](../../../sources/studio.md#12-pattern-id-guided-supporting-retrieval)
allow a node link and structural key to differ. The [runtime profile](../../../../../specimen-studio/public/RUNTIME-PROFILE.md)
documents linked dictionary recall. The [starter](../../../../../specimen-studio/native/specimen-kernel/src/mutate.rs)
uses the same behavior for its Recall node. These examples support retaining
the existing behavior. S16 remains open at C0 and its test result in the
register remains unknown.

## Observed behavior

The [fixture](../../../../../specimen-studio/conformance/support-context-v1.json)
defines fourteen independent cycles. Each starts with a seed specimen emptied
of nodes, attachments and resources. Normal node and dictionary save commands
generate the identifiers. Each test first verifies the actual IDs.

- `a` means “shore report” → “calm”, the activating input.
- `v` means “light house” → “lamp”, the vote's literal key.
- `d` means “report shore” → “reverse”. It has the same structural address as
  `a` and no link. Reversing the input makes it the matching record.
- `w` means “orchard” → “fruit”. Its address differs from both keys. Its
  optional link is the voting node's Pattern ID except in the explicitly
  unlinked controls. Its valence and intensity are zero, as for the other
  dictionary entries. “Unrelated” describes its wording, not a relevance score.

| Context | Eligible references in vote order within each node | Observed answer |
| --- | --- | --- |
| Paired input and literal lookup, link present | `vaw` | calm / lamp |
| Same lookup, link absent | `va` | calm / lamp |
| Reordered insertion | `vwa` | calm / lamp |
| Reversed input | `vdw` | reverse / lamp |
| Same address, two distinct voting nodes | Sensor `vaw`, Peer `wa` | Sensor emitted “calm / lamp”. Peer requested “orchard” and emitted “fruit”. |
| Missing input, vote or both dictionary terms | `vw`, `aw`, `w` | Only missing positions returned “No matching supporting resource.” |
| Dictionary lookup for orchard, linked or unlinked | `wa` | fruit |
| Thesaurus lookup for the same term | `wa` | No matching supporting resource. |
| Literal key and broad dictionary recall | `vaw` linked, `va` unlinked | Both returned lamp and the light house and shore report entries. Only linked recall included “orchard: fruit”. |
| Negated input | No votes | That action is inhibited. |

Every command stream also refused an attempt to save a nonexistent node
link. The tests check the Retrieve, Deep scan and Vote counts, concrete
references, exact answer text, source votes, contributors, unchanged
dictionary and recorded history. The browser revalidates serialized state.
The saved references identify support eligible for a vote. A selected
reference alone cannot establish which text appeared in its answer.

Each output row contains the case name, status, streamed Compose candidate
visits and per-node results sorted by node name. A node result contains its
name, ordered support references encoded with the letters above and exact
segment text. Candidate visits include both vote and composition lookups.
Linking orchard raised the paired count from six to eight. These are
post-index visits, excluding index construction. They measure neither
elapsed time nor the number of values emitted.

## Reproduce

Run from `specimen-studio/` with the pinned Rust toolchain, local WASM target,
cached dependencies, Bun and Chrome. Use a private disposable directory.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
scratch=$(mktemp -d ../../.work/codex-wdbx-s16-review.XXXXXX)
crew run codex-wdbx-review -- nice -n 12 sh scripts/pinned-cargo.sh test --offline --locked -p specimen-wasm --test support_context -- --nocapture --test-threads=1
crew run codex-wdbx-review -- nice -n 12 bun run build:wasm
crew run codex-wdbx-review -- nice -n 12 bun test tests/support-context.test.js
crew run codex-wdbx-review -- nice -n 12 bun run build
crew run codex-wdbx-review -- nice -n 12 bun tests/worker-transport.e2e.mjs --profile "$scratch"
```

The [native test](../../../../../specimen-studio/native/specimen-wasm/tests/support_context.rs)
uses the Rust dispatcher on a fixed host. [Bun](../../../../../specimen-studio/tests/support-context.test.js)
and the [offline Chrome harness](../../../../../specimen-studio/tests/worker-transport.e2e.mjs)
share a [client-side test](../../../../../specimen-studio/tests/support-context.js).
Chrome runs on fresh pages with and without worker dispatch. The harness
verifies the built asset references and WASM bytes, one real worker,
fourteen cycle messages, matching Compose events and job completions.
Each host checks the fixture's expected rows before printing its
`support-context-v1` array. Compare the compact JSON after that marker.

## Local receipts

Production sources match `5aac0b915a08631805693aeed5c101703cc7b406`.
The fixture SHA-256 is
`296f5796b3cb6715bbff30be176299de3bcf94b94344143535b7ca4417ce6bc7`.
The seven observed arrays across the focused runs and rebuilt Bun and
Chrome checks matched byte for byte. Each measured 1,050 bytes without a
trailing newline, SHA-256
`47a673fd89af2b11c57bbcd6da0a21549cce28f93482ea00c17c09acedaf2f40`.
The rebuilt WASM measured SHA-256
`67792723bb2ccec50d472e9dc7741e68c7268d8bae2a75c6bd975929a85f341e`.

| Local crew logs on 2026-12-20 | Check |
| --- | --- |
| `041313-10856`, `041315-10919`, `041315-10838` | Focused native, Bun and Chrome inline/worker observations |
| `041325-11102`, `041327-11123` | Studio lint and native checks passed |
| `041337-11439` | 393 native tests passed. One GPU parity case required qualified hardware and was skipped. |
| `041406-13171`, `041418-13529` | Browser gate passed 244 Bun tests and built the client. Chrome 159.0.8154.113 passed inline and worker checks again. |
| `041421-11090` | Chrome passed core workflows, accessibility at three widths, component checks and seven usability cases. |
| `041511-14754` | Compared arrays, built WASM and source scope. |

All paths share the Rust kernel. This evidence covers the specified text-v2
examples only. It leaves general semantic relevance, other normalization
rules, desktop UI, other browser engines and independent qualification
open. No production source, historical packet or register changed.
