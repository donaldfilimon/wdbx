# Execution reconciliation v1

Every one of the 163 frozen requirements is reconciled to its owner, task,
qualification plan and inspected local references. All remain **open/C0**.
This is an execution inventory, not an evidence promotion schema.

- **131 candidate mappings** have direct, hash-pinned partial implementation and
  test references. Candidate code/tests do not establish complete requirement
  coverage, successful current execution, research efficacy or product conformance.
- **16 local gaps** identify missing direct qualification or local implementation
  work, with inspection references and exact frozen design/acceptance obligations.
  A gap does not claim no adjacent code exists.
- **16 external gaps** require ABI/consumer owners, installed platform artifacts,
  signing authority, separate hosts or elapsed operational evidence. Inspecting
  local workflows or sibling gateway source does not satisfy those obligations.
- **14 historical review/receipt pointers** remain unqualified; current review
  conclusions are recorded separately. No review is inferred from source presence.
- **7 scoring-packet review pointers** (the 2026-10-23 scoped reviews and
  rereviews under `evidence/2026-10-23-scoring/`) are also unqualified. Together
  with the 14 above, the register cites 21 unique review paths.

Local gaps: G01, G02, G05, G12; CH01, CH02, CH04, CH26; S16, S18, S24,
S28, S32, S36, S37, S41. Each acceptance gap repeats its exact frozen
case and requires direct positive/boundary/negative assertions.

External gaps: G10, G11; P05.01–P05.04; P10.01–P10.04; OS01–OS06.
All other IDs have candidate mappings. These classifications are routing and
inspection results, not completion findings. Subsequent implementation packages
must attach direct requirement-level source, tests, artifacts and independent
review; evidence promotion requires a separately reviewed schema and verifier.

## Historical source audit

The audit compares all listed files in three existing source manifests: old-profile
reader 7/7 matching hashes, private Rust complete-episode decoder 11/13, and Python
decoder 9/9. Mismatches are recorded individually. Current module-entrypoint/test
changes are explicitly observed against retained historical expected hashes.
Agreement establishes byte identity only. It does not rerun gates, qualify
unlisted dependencies, verify external raw logs, establish ABI agreement or
prove behavior. A source change invalidates its observation until explicit audit;
never automatically repin to hide drift.

The [2026-12-19 reference review](evidence/2026-12-19-register-review/reference-refresh.json)
records the measured changes to 172 current references across 13 files.
They affect 87 candidate requirements and 10 local gaps. The register retains
its original metadata, path sets, classifications, blockers and historical
audits. All ten affected gaps have inspection references only for those paths.

Studio keeps local substrate path dependencies. Old git-pin guidance and gate
receipts do not override that decision. Inspection included Studio's AGENTS.md,
native canonical adapter, browser storage, kernel/conformance tests, platform
collector and local ABI gateway source. The native adapter is opt-in unsigned;
browser canonical and full cross-repository complete-envelope adoption remain
open. The old digest-COSE witness remains encoding-only. Separate private full-payload
P1 signing/verification, synthetic trust and admission simulation now have
partial candidate mappings; the bounded libsodium matrix and retained PyCA
failure do not establish ratification, persistence or production qualification.
No live store is used.

Studio observation inventory `studio-research-v1.json` records all 46 S cases and
18 D decisions verbatim, with current source identities, source-only baseline
limits and explicit blockers. Six reviewed identity/table mechanisms and one
synthetic native/WASM witness remain separate from whole-case qualification.
The artifact promotes no claim; all 163 requirements remain open/C0/unknown.

## Validation

Run separately from product gates:

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tools/check_completion.py
PYTHONDONTWRITEBYTECODE=1 python3 tools/check_completion_execution.py
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tools/tests -p test_check_completion_execution.py
```

The standard-library verifier rejects missing/duplicate IDs, routing drift,
contract/source hash drift, escaping paths/symlinks, malformed reference shapes,
missing audits, false promotion and invented current test results. Every ID
requires a typed reconciliation, reason, inspection and qualification-plan refs.
Candidate entries require source and test mappings; gap entries cannot imply
candidate coverage.

The checker independently pins the frozen contracts and `candidate-paths-v1.json`.
That catalog fixes each ID's disposition and exact source/test/inspection/plan
identities, so repinning the register or substituting an unrelated valid plan hash
cannot silently shrink coverage. Catalog changes require explicit review and a
checker-pin update. `review-artifact-paths-v1.json` likewise fixes each ID's exact
artifact and review paths, so artifacts cannot be stripped and review pointers
cannot be added without a reviewed catalog change; gap rows carry no review
pointers. The checker also compares the count bullets above and the expanded
local/external gap ID lists with the pinned catalogs. Neither validator assesses
scientific or cryptographic adequacy. Run the original completion checker too; frozen C0 inputs are unchanged.

## Historical language observation packet

The prior language packet is `evidence/2026-10-22-language/final-fix/`. Its counts, gates and pending review below describe that historical snapshot. Its
`requirement-mapping.json` and `current-source-manifest.json` route the additive
language/text/scanner/route APIs and direct tests to frozen S/D, P08 and chapter
requirements. The earlier observation wave moved only S05/S06 from local gap to
partial candidate; this final fix changes no dispositions. Counts remain
120 candidates / 27 local gaps / 16 external gaps, with all 163 requirements
open/C0/unknown, 46 S rows and 18 D rows verbatim, and the same 15 observation IDs.

The combined review's three Important findings are addressed by quote-opaque full
condition comparison, typed refusal of contradictory utility controls, and
borrowed table/target preflights before query materialization. Three small API/
assertion Minors are addressed: ordered scanner component names/count, shared
lexical complexity counting, and callable registry names/aliases. Independent
scoped rereview remains pending; this is not preapproval or scientific acceptance.

The root ran four separate Studio gates after absolute product-source freeze;
`final-fix/gates/summary.json` records all exit 0 and unchanged source hashes:
221 browser/unit passes, 228 native passes plus one existing ignored test, lint
and native all-target Clippy. Actual feature-WASM/native language traces match
at 151812 bytes, SHA256
`743d07418aadbe60c704d0d934c2bffb237e62e1e39c162ad731aba7d4a8e4d9`.
The independent comparator rejects digest and component-label corruption with
exit 1; default WASM is only compiled/export-inspected. Existing identity probe
parity is unchanged at 4205 bytes and its original hash. See the new raw runtime
folders, commands and `check-final-closure.py`; the old closure remains historical.

The original 23-file legacy baseline is never repinned: 22 files are unchanged,
and one exact reviewed immutable O(1) `HybridTable::entries()` accessor is added
to identity/mod.rs. Removing exactly that accessor reproduces the original bytes;
IDs, identity acceptance, saved schemas, locks and goldens remain unchanged.
All earlier manifests/logs/receipts remain byte-preserved historical evidence.

Read `language-v3-profile.md` for the bounded interpretation. Exact canonical
decimal capture comparisons remain separate from finite f64 arithmetic; +20/-20
missing-component outcomes are unchanged. Logical work reservations are not
elapsed-time or global-scheduler qualification. Bun 1.4.4 canary versus CI 1.4.0,
missing-libLLVM stripping diagnostics, dependency/build-script/future-compatibility
warnings and browser-build limitations remain attached to these executions.
Active engine/ID/save migration, durable utilities, real host authorization/effects,
full research controls/efficacy, scheduler/ATP/voting, ABI-owner receipt and
hardware/platform/UI/elapsed-operation qualification remain open.

## Scoring and orchestration observations (2026-10-23 packet)

The counts in this section describe that packet's snapshot; the current register
counts are the 131 / 16 / 16 stated at the top of this file and in the Wave 1
tranche 1 section below. The packet is `evidence/2026-10-23-scoring/register/`,
with final runtime and scoped review receipts in `parity/canonical-final/` and
`parity/review-fix1/`, and four separate Studio gates in `gates/review-fix1/`. The
resolved mapping is also copied to
`evidence/2026-10-23-scoring/evidence/requirement-mapping.json` for final-review
routing. Only S07–S15 moved to partial local mechanism candidates, leaving 129
candidates / 18 local gaps / 16 external gaps at that packet. All 163 requirements
remain open/C0/unknown; all 46 S and 18 D frozen rows and baseline observations
remain. There are 24 distinct bounded observations, preserving the previous 15
IDs.

S07/S08 expose exact rational supplied-ATP, strength and jitter policy, with
inclusive endpoints/thresholds and draw accounting. These numeric policy fixtures
are distinguished from actual prepared-entry scanning. S09 emits two separately
qualified entries on one node and separately exercises explicit attachment targets.
S10's graph test uses three distinct NodeRefs and preserves IntermediateFact,
explicit dependencies and origins. The scorer-only complementary test uses one
NodeRef and is separately scoped. S11 exercises actual Thesaurus fanout, typed
scoped redundancy, exemptions, abstention and provenance. Typed equality does not
establish linguistic semantic equivalence; selected legacy Expr actions and typed
inhibition metadata remain inert declarations.

S12/S13 validate host-supplied hard/soft remainders, capture containment, completion
barriers, depth, repeated visits and retry atomicity. Semantic completeness of an
unmatched partition and trusted discovery/authorization remain host obligations.
S14/S15 pin one broker's queue/cleanup limits, FIFO 8:1, quarantine and generation/
incarnation fencing protocol. The 1501 fixture completes leases with None: it
establishes logical accounting/drain, not 1501 actual scanner executions or measured
physical concurrency. Separate small runtime scenarios actually score entries
before completion. Hosts may create independent brokers; global ownership and
actual worker termination/fencing remain unqualified. Restart is not save/load.

D06–D08/D16, P08.03/P08.09/P08.10, CH09/10/11 and bounded CH14/18/20/23 gain
precise mechanism routing. Supplied ATP modulation does not implement full
D10/P08.05/S24/S25 dynamics. No new S16/S18 support retrieval, S26–S29 feedback or
S39/S40 raft-range qualification follows. Exact decimal capture comparison remains
separate from finite f64 computation and sampling.

The original orchestration review is CHANGES REQUIRED; fix1's scoped PASS resolves
I1/I2. Intermediate target-layout decision failures and the attachment delta of 68
remain in their original raw receipts. Canonical-budget fix1 replaces attachment
Context/Visit/Arc/capture and policy Span charges; all 14 new production modules
are audited free of layout-based policy expressions. Private logical-charge-v1 is
versioned logical accounting, not physical allocation/memory or ABI acceptance.
Contribution scalar and collection logical charges are both 2048.

Actual final feature-WASM/native execution has matching 243,932-byte semantic
projections, SHA256
`7125a31a9932c95a0df0cf42c505cfe988c29653d9d36f10237f7fa7182be4d8`,
24 fixed-boundary outcomes and 68 equal logical diagnostics, with zero host calls.
Architecture-labelled raw wrappers remain unequal (250864/250863 bytes).
The normal comparator rejects arithmetic, quarantine and fixed-boundary corruption
in three separate processes with exit 1. Default WASM is compiled/export-inspected;
only feature WASM is instantiated and executed. Probe review originally required
an Important lint-binding fix; the rename-only fix and scoped rereview PASS preserve
the assertions and reuse hash-qualified native/WASM artifacts. Minor M1 defining
per-ID input-pin hardening remains nonblocking final triage. Finite vectors and
independent math checks do not establish all-target or scientific qualification.

Root's four fresh Studio gate receipts record exit 0 and 324 source identities
unchanged before/after each command: 221 browser/unit passes plus production build,
lint, 311 native passes plus one existing ignored test, and native all-target
Clippy. These tests were not rerun by the evidence worker. Broad native-test and
native-clippy logs still contain rust-objcopy SIGABRT/dyld missing-libLLVM warnings;
possible replay is unadjudicated. The isolated objcopy-load/build repair is
separately qualified and does not establish clean broad-gate linking. Existing
AdmissionSimulator import/block futurecompat, browser chunk/static-analysis limits
and local Bun 1.4.4 canary versus CI 1.4.0 remain attached. The ignored test is not
passing qualification.

The new observation closure checks current safe references, historical byte
preservation, 80 preservation-baseline files, three frozen baseline files, exact
nine-disposition change, current 40-file tranche manifest and final supplied
runtime/gate receipts. Frozen checker/37-test receipts are reused only with their
recorded input-hash qualification. Mutable execution checker/27 mutation tests and
closure are run under current Python and /usr/bin/python3. These are inventory
checks, not acceptance or scientific adequacy. Final whole-tranche independent
review is still pending; scoped reviews do not imply that approval.

Active engine/commands/feedback cutover; ID/save/import projection/migration;
durable versioned utility ingestion; real host contact authorization/effects;
complete research efficacy, contamination controls and adjudication; durable ATP;
full operational scheduler/voting/budgets; ABI-owner receipt; OCR/model/GPU;
all targets, installed desktop, browser UI/theme/accessibility and elapsed-operation
qualification remain open. No live store or efficacy holdout was used.

## Wave 1 tranche 1 lifecycle observations (2026-10-26)

The packet is `evidence/2026-10-26-wave1-tranche1/`. S29 and S33 move from local
gap to partial local mechanism candidates: 131 candidates / 16 local gaps / 16
external gaps. All 163 requirements remain open/C0/unknown. Direct kernel
assertions live in `specimen-kernel/tests/lifecycle_local_gaps_v1.rs`, with
`requirement-mapping.json`, test logs and mutant sensitivity logs. S29 asserts
same-patternId peer preservation through `mutate::feedback`, including survival
of an unrelated attachment; S33 asserts `engine::maintain` keeps four recipient
slots and adds no fifth. Fixtures are synthetic FixedHost states; saved-store,
import, browser/WASM parity, UI and independent review remain open.

S32 was briefly routed as a candidate and is withdrawn back to its original
local-gap row. The frozen design (`synthesis-contract-v1.md:131-132`,
`designs.json`) retires tail slots by recipient-ref order, not array position,
and stores the selected mapping and permanent retired refs atomically.
`engine::maintain` truncates by array position and stores neither. The adjacent
`shortening_mechanism_*` tests describe current behaviour only and are not S32
evidence. The same packet records an explicit pin refresh for
`crypto/admission/mod.rs` (`reference-refresh.json`); no other pins changed.
