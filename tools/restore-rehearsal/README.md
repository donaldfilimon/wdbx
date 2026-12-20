# Restoring a WDBX peer after a deletion

A restored peer can appear up to date **against its own backup** while
the current owner has already deleted a record. This local experiment
reproduces that gap with synthetic, content-free records. It also verifies
that a completed authorized import removes the target from both served
views, preserves unrelated records and survives two more opens.

The experiment concerns ABI C15 and C16. It follows the
[retained-copy assessment](../../docs/completion/execution/evidence/2026-12-20-review/README.md)
at `6a075c6`. That earlier packet deliberately checks an exact revision
and four review files. Its revision boundary remains unchanged.

## Reproduce

Run from the repository root with Python 3.11 or later, the pinned
Rust 1.99.1 toolchain and the existing offline Cargo cache.

```sh
python_path="$(command -v python3)"
export PATH="$(dirname "$(rustup which --toolchain 1.99.1 cargo)"):/usr/bin:$PATH"
crew run codex-wdbx-restore -- nice -n 12 "$python_path" tools/restore-rehearsal/run.py
```

[The runner](run.py) checks the Cargo files, toolchain pin and crate
sources against `8e280ff2cff8d3a301f3e8b67419cdf438df1988` before
and after the run. It builds the library with one job and locked, offline
dependencies. It then compiles the separate Rust test with that exact
artifact, checks both test names and runs one test at a time. Its default
target is private and temporary. To reuse an isolated build cache outside
the checkout, set `WDBX_REHEARSAL_TARGET` to that cache.

The test executable receives only the runner-created temporary parent.
Each test creates its own new directory. No user profile, external service,
account or supplied credential is involved. The fixtures use the existing
federation test identity APIs in memory. No product code, authorization
rule, key lifecycle or stored user data changes. The runner releases the
temporary fixtures on exit. Fixture cleanup provides no deletion evidence.

## What the two tests observed

[Origin scope and expiry](restore.rs#L159) uses explicit synthetic
guild authority. A member-class record and a guild record are visible to
the owner. A human reader sees only the guild record, and another guild's
owner cannot query the first guild. A redaction request against a live
target fails. One millisecond before the configured deadline no item is
due. At the deadline exactly one is due. The ordinary expiry write
records a tombstone and a collection plan retains it. The plan is inspected
without applying it.

After expiry, the other guild's owner and the local writer are both
refused when requesting redaction. The authorized owner records the
request. On both subsequent opens the same request is idempotent, the
historical event identities survive, and the active query excludes the
target. The grant addresses a member class. It does not identify an
individual person within shared storage.

[Peer recovery](restore.rs#L383) copies the closed synthetic peer's
durable files, lets a separate active peer catch up and restores the old
copy into a new isolated directory. The table reports measured checkpoint
and deletion watermark pairs. No client was connected to either peer.

| Stage | Checkpoint | Deletion watermark | Direct observation |
|---|---:|---:|---|
| Fresh peer before expiry | 1 | 0 | Current owner position matches. A missing owner position, wrong origin, wrong scope and either counter falling behind fail the test comparison. |
| Origin reopened after forget | 1 | 0 | The redaction request survived. Publishing the deletion is a separate action. Repeating its publication after reopen preserves the same sequence. |
| Current peer after authorized update | 2 | 1 | The original target is absent from its active view. |
| Restored old backup | 1 | 0 | Both raw served APIs return the old metadata. The backup's own old position would accept it. The current owner position rejects it. A grant for another scope cannot import the update. |
| Restored peer after one new record, then restart | 1 | 0 | A partial import persists the first new receipt. Both raw served APIs still return the old metadata. |
| Authorized import resumed | 2 | 1 | Exactly one further record arrives and two already present records are skipped. The target is marked forgotten. |
| Two independent reopens | 2 | 1 | The same bundle is idempotent. Checkpoint 1 is refused as stale. A later checkpoint 3 with watermark 0 is also refused. The single and list views return the three expected live records and exclude the target. Original receipts survive. |

The live exporter supplied the checkpoint binding and watermark for
the test comparison. The test inspected the intentionally stale raw
projection only to demonstrate the missing barrier. The production
importer has no such comparison with an independently current owner.

### Bounded copy inventory

| Surface and owner | Observed after reconciliation | Outstanding obligation |
|---|---|---|
| Origin episode ledger and sidecar | Original receipt, tombstone and three requested derived-copy kinds remain. | The request covers index, export and cache. No consumer completion or key destruction is implied. |
| Origin exporter | The deletion sequence survives reopen and repeat publication. | Confirm propagation to every actual destination separately. |
| Active and restored importer | Both exclude the target after authorized synchronization. A historical import receipt remains. | Independent offline peers and interrupted replicas need their own current-position checks. |
| Old backup, prior export and lagging exporter fixture | The synthetic test retains these historical objects while the two live projections are reconciled. | Quarantine, handling and eventual disposition belong to their owners. No physical removal was attempted. |
| External consumers | No live caches, indexes, archives, training derivatives or custodians were contacted. | Their existence, retention and destruction remain unverified. |

## Proposed additive API for a recovered importer

This proposal has no production implementation. The existing
[importer](../../crates/abi-wdbx/src/v3/federation/importer.rs) opens its
local ledger and state. Its `served_record` and `served_records` methods
know only locally applied deletions and conflicts. On an interrupted
import, records can be durable before the deletion list and checkpoint
are applied. The current [state](../../crates/abi-wdbx/src/v3/federation/state.rs)
tracks counters per origin. Equal counters alone cannot establish scope,
completeness, permission or freshness.

1. Add `FederationImporter::open_recovering` with the existing open
   inputs, returning a `RecoveringImporter` that privately owns the
   importer. It exposes progress and the existing authorized import
   operations only. It has no raw serving, dereference or extraction
   method. Existing active-store callers keep their API. Restore callers
   must select this entry point before exposing any data.
2. Add `RecoveringImporter::reconciled_view` returning a borrowed,
   origin-and-scope-bound `ReconciledView` or a typed refusal. The trusted
   host must supply the current owner's position independently of the
   restored files. Bind it to the existing peer identity, origin, scope,
   completed checkpoint, exact bundle digest and deletion watermark.
   Preserve existing caller, grant, residency, revocation and conflict
   checks. A current position supplies no authority.
3. Require a matching completed import with the expected scope and
   digest, no pending records beyond it, and confirmation of the required
   applied deletions. Keep the restore unavailable if the owner is offline,
   the position is missing or stale, a checkpoint is disputed, the scope
   cannot be verified, or a partial write remains. The current origin-wide
   counters need a verified scope binding from the current bundle or a
   separately reviewed durable completion receipt. A bare pair of numbers
   cannot substitute for that binding.
4. Restrict both served views to that reconciled origin and scope. Acquire
   a fresh view after restart or changes to authority, checkpoint or
   deletion state. Reuse the current importer to resume after interruption.
   Never make a stale view the fallback when reconciliation is unavailable.

The trusted host still needs a way to obtain a current position and to
withhold every recovered read path until it has one. Existing raw open
remains compatible and cannot identify a restore by itself. Before product
adoption, test those host entry points, concurrent changes, multi-scope
imports, incomplete durable writes and real offline restore procedures
independently. This exercise establishes no multi-host release, physical
erasure, cryptographic custody or blanket retention qualification.
