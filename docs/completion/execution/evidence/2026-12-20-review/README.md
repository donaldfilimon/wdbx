# Review of the sixteen local WDBX gaps

The [case map](packet.json) links each gap to observations, named tests or
repository checks, implementation files, reports and the evidence still
missing. All sixteen remain **open, C0, unknown** in the unchanged
[execution register](../../register-v1.json). A negative case may be a
refused request, a deliberately missed update or a control that preserves
state. Only the observations in each row are attributed to the named tests.

| Gaps | What to inspect | Scope limit |
|---|---|---|
| G01, G02, G12 | [Revision, paths, synthetic fixtures and workspace boundaries](../2026-12-20-studio/profile-isolation.md) | A review of specific revisions cannot establish the absence of external actions. |
| G05 | [Corrections and logical forget](../2026-12-20-studio/personal-memory.md), [search, replay and cancellation](../2026-12-20-studio/profile-isolation.md) | The trusted host supplies tenant and subject. Earlier blobs and history can remain. |
| CH01, CH02, CH04, CH26 | [Shared address across 23 nodes and 42 entries](../2026-12-20-studio/node-boundary.md) | Native reopen and WASM document validation are distinct. Worker dispatch was disabled in the WASM fixture. |
| S16, S18, S24, S28 | [Support keys, post-index visits, ATP and strength](../2026-12-20-studio/acceptance.md) | Counts exclude index construction. A JSON round trip exercises serialized state in memory. |
| S32, S36, S37, S41 | [Slot history, arithmetic aliases, idle work and lookup selection](../2026-12-20-studio/acceptance.md) | Local arithmetic rules, injected timers and synthetic timings leave the broader contracts open. |

Start with a row in `gaps`. For example, S24 names `atp`, which resolves
in `suites.cycle.tests` to the complete Rust name. Its suite identifies
the source path and the native receipt. The row describes the check one
millisecond before the cooldown ends and at the first permitted recharge.
The same lookup works for all 40 product tests and four repository checks.
The scope controls run inside the earlier Python checker. They are not
separate Cargo tests.

## Reproduce the review

Use Python 3.11 or later from the WDBX repository root. The first command
checks only the sources and mapping. The second additionally requires all
four original local logs. The third command runs isolated checker tests.

```sh
export PYTHONDONTWRITEBYTECODE=1
review=docs/completion/execution/evidence/2026-12-20-review/check.py
revision=8e280ff2cff8d3a301f3e8b67419cdf438df1988
python3 "$review" "$revision"
python3 "$review" "$revision" --runs ../.work/runs
python3 -m unittest discover -s tools/tests -p test_local_gap_review.py
```

The Studio observations refer to the work committed as
`d4de4b90b238d0298561ba7323442486e0f0829f`. The full native gate recorded
382 passing tests and one GPU-only skip. The browser gate recorded 231
passes. Those runs preceded the subsequent WDBX search change. The separate
substrate revision `8e280ff` added three source changes and one regression
suite. The reviewer should inspect that four-file delta independently.
Studio has a local WDBX dependency, so unchanged Studio source alone cannot
establish that the same gates ran with a newer dependency.

The checker compares 35 local paths with both commits, uses the existing
execution validator and reuses the scope checker's path and workspace
functions on the historical diff. It accepts only this evidence directory's
three named files and the single Python test as an overlay. It declines
source drift, a different review revision or an unrelated worktree change.
The exact packet digest also binds each case to its test and its remaining
questions. Changes require a fresh review.

With `--runs`, the checker reads the four named files, matches their
SHA-256 digests and checks the actual suite plus each passing test name,
the historical scope summary and the source-size result. These records
were observed locally. Hash matching checks their identity and cannot
authenticate the original environment or independently reconstruct the run.
The logs stay outside Git. Without them the result says receipts were
not inspected. Neither mode launches the product. The earlier
[checker](../2026-12-20-studio/check-profile-scope.py) retains its original
exact-revision behavior.

The coordinating reviewer checked the packet digest, sampled the case
mapping and ran the four-receipt mode. A subsequent negative test exposed a
browser suite boundary error. The corrected parser requires the pass inside
the named suite even when the preceding suite contains no tests.
[Checker tests](../../../../../tools/tests/test_local_gap_review.py) cover
substituted sources and test names, ignored or misplaced passes, duplicate
results, invented claims, absent receipts and wrong revisions. This review
does not confer independent product qualification.

## Read-only handoff for ABI C15–C17

These are ABI ledger identifiers. They are separate from WDBX's historical
C-numbered rows. The source of the handoff is ABI
`docs/verification/2026-10-27-c01-c44-execution-ledger.md` at `8a11aa9`,
section A5 of `docs/plans/2026-10-25-complete-abi-and-lylx-handoff.md` at
`e22cda7`, and `docs/verification/2026-12-10-local-slices-receipt.md` at
`61fd77b`. The following assessment uses WDBX at `8e280ff`. The packet
does not verify ABI files, external services or physical media.

### C15. Assign each retained copy to an owner

| Owner and surface | Available observation | Next evidence |
|---|---|---|
| WDBX versioned storage | `crates/abi-wdbx/src/v2/lifecycle.rs` exposes `migration_status` and `open_versioned_read_only`. | Inventory active and older generations, segments, writer journals, checkpoints and archives separately in disposable stores. A current snapshot omits earlier retained copies. |
| WDBX episode store | Under `crates/abi-wdbx/src/v3/episode/store/`, `scoped_read.rs` provides actor-scoped receipts. `expiry.rs`, `deletion.rs` and `gc.rs` expose retention and request state plus a collection plan. | Join content-free target identities to existing retention, hold and request records under current authority. A host-only accessor is not a client authorization boundary. |
| Studio profile host | `specimen-studio/native/specimen-core/src/persistence.rs` and `personal.rs` separate canonical episodes, snapshot, journal, content blobs and per-profile active views. | Attribute each old revision, blob, tombstone, term index and pending job. Verify cached views disappear after invalidation while older physical copies remain visible in the inventory. |
| WDBX transport and peer owners | `v3/offline/outbox.rs` provides operation views and asset progress. `v3/federation/importer.rs` exposes applied deletion watermarks, peer state and served records. | Reconcile pending operations, partial chunks, exported bundles and foreign records at each origin. Keep an unavailable peer outstanding. |
| ABI, Abbey and each external operator | The ledger can request redaction of embedding, index entry, export or cache. The consumer owns the retained copy. | Obtain independent receipts for each index, summary, history, export, training derivative, replica and backup. No coverage claim for an unobserved system. |

A feasible next test uses synthetic owners and opaque references to record
each copy's originating event, storage owner, retained state, applicable
deadline or hold, outstanding request and last verified receipt. Include
one unavailable owner. Missing evidence must remain unknown. Keep the
inventory free of raw payloads and respect existing scope checks.

### C16. Reconcile interrupted deletion and restored state

Existing tests in `crates/abi-wdbx/tests/` provide separate controls.
`v3_lifecycle_fault_matrix.rs` covers a blocked GC rename followed by
reopen and retry, interrupted retention writes and tombstone replay.
`v3_deletion_lifecycle.rs` covers a durable redaction request and the
unknown-deadline case. `v3_holds_revocation.rs` covers a held candidate.
`v3_federation/deletion.rs` checks a stale origin watermark after a
deletion has reached the importer. These are local fixtures. A restored
importer that has lost its latest watermark is a distinct case.

The next experiment should keep a synthetic pre-deletion restore isolated
from serving. Compare current `retention_state`, `redaction_state`,
`object_key_destruction_state` and the surviving tombstone with the
origin's current deletion watermark. Interrupt between request persistence
and consumer acknowledgement, then reopen twice. Confirm the existing
hold and guild rules still govern each step. Check the stale snapshot,
queued work and cached results before and after reconciliation. A missing
authoritative checkpoint must leave the restore unavailable. Require an
unchanged event identity, no duplicate completion receipt and no serving
of the deleted item after reconciliation. No automatic restore quarantine
or completed multi-host protocol is established by the present tests.

The `member_scoped` flag in `query/project.rs` distinguishes a class of
records. It cannot identify an individual member. The trusted local profile
boundary does not replace a durable owner binding in shared storage.
An authenticated owner contract is still needed before member-wide erasure
can be claimed.

### C17. Keep request and execution evidence separate

`deletion.rs` exposes `decide_object_key_destruction`,
`commit_object_key_destruction` and `object_key_destruction_state`. The
receipt records a request. The local test
`an_object_key_destruction_is_refused_for_a_live_target_and_allowed_for_a_forgotten_one`
does not demonstrate provider execution. A further local test can reopen
after a request, replay the same request and verify that a missing provider
acknowledgement leaves execution unconfirmed. An authorized custody operator
must supply separate evidence for provisioning, rotation, revocation,
recovery and destruction, including unavailable or locked providers.
Logical refusal, confirmed key destruction, media cleanup and backup removal
each need their own evidence. No authority, policy, credential lifecycle or
live store was changed in this review.
