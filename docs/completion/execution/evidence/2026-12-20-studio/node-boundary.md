# One shared address, many independent records

This observation uses the production text-v2 paths from `9fcdf91`.
The test names, the shared input and the expected results are local evidence
for parts of CH01, CH02, CH04 and CH26. They leave the frozen qualification
register unchanged.

## Reproduce from Studio

- `sh scripts/pinned-cargo.sh test --locked -p specimen-core --test node_boundary`
  exercises the native host, threaded search and a temporary canonical store.
- `bun test tests/node-boundary.test.js` uses the production WASM module
  produced by `bun run build:wasm`. It disables worker dispatch for this test
  and round-trips the document through JSON and the browser validator.

Both focused tests passed. The WASM test made 31 assertions. Both suites
consumed the same fixture. The subsequent Studio gates passed 373 native
tests, with one qualified-GPU case ignored, and 231 browser tests plus
the build. A first native run caught an incorrect fixture
total of 22 nodes. The actual construction makes one multi-entry node,
21 additional numeric nodes and one word-form alias, giving 23 nodes and
42 entries. The corrected fixture preserves the same entries and checks.

## Source to assertion map

The authority is `public/WDBX-Specimen-Architecture-Specification.md`.
The following paths and counts refer to this workload only.

| Chapter | Direct assertion | Scope remaining |
|---|---|---|
| CH01, R01–R04, R13 | One Pattern ID indexes distinct references. An exact duplicate original is rejected. A 21st entry at the default per-node limit is refused without overwrite. Explicit peer creation succeeds beyond 20 nodes. | Reconcile the other resolution rows against the shipped paths and separate proposed rules from runtime decisions. |
| CH02 | The same address yields 42 retrieval candidates. Four progress checkpoints reach 13, 26, 39 and 42. The input `station 99` retrieves that bucket and produces no votes. For `station 10` two original spellings meet the threshold, and each output names its own vote and node. | The workload uses the pattern population, retrieval, voting and composition. Other organs and host capability boundaries still need direct behavioral checks. |
| CH04, I02–I07, I09, I17–I18, I22 and I24 | Distinct originals survive. Two endpoint scores have zero jitter. One selected contributor loses its final strength point. Peer node values stay unchanged. Replaying the same feedback fails. Native close/reopen and ledger rebuild agree on the document and one tombstone. | This exercises portions of the listed invariants. Check negative endpoints, attached and idle comparisons under I14's shared cap, slot history across edits under I19, yielding and disjointness, and full-organ persistence separately. |
| CH26 | The table rows for pattern storage, contributor feedback, duplicate IDs and address/retrieval/reasoning have direct probes for the behavior above. | Complete the source-by-source review for all 29 map rows. In particular, duplicate address handling does not establish global scan accounting or the contact ledger. |

The closest acceptance cases are S01, S02, S03, S07, S10, S29, S40 and
S44. The shared scenario covers only part of those cases. The
historical register still routes 38 S cases to candidates and eight to
local gaps. The latter eight now have separate direct observations in
`acceptance.md`. Every one of the 46 cases and all 18 design decisions
still require a full evidence and parity review. No held-out efficacy,
physical GPU, OCR, live model or release claims follow from these tests.

## Measured SHA-256 values

| Path within Studio | Digest |
|---|---|
| `conformance/node-boundary.json` | `018a136ab0cf910d0cab876a5d241df1b3b04b3b84cc16849036e441443ea7a1` |
| `native/specimen-core/tests/node_boundary.rs` | `d34416f3dd0bc465b521712055a956dbe1da0373d5397ce021c58e9b8adddb90` |
| `tests/node-boundary.test.js` | `cdc855a30c88e145304c23a067a07a2ddad532e400605f1c2fd7a4620addd747` |

## Continuing local controls

G01, G02 and G12 remain per-revision checks. This run used the canonical
main checkout, explicit Git paths and synthetic test data only. No changes
to `crates/` were present relative to `ba4eca7`. The root size checker
passed and excludes the separate Studio workspace. Direct manifest and
lock checks found three local dependency edges from Studio to this
checkout's ABI crates and no registry or Git source on the two local
packages. These observations apply only to the checked revision.
