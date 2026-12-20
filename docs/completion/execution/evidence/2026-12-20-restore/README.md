# Optional read barrier for a restored federation peer

The [original synthetic rehearsal](../../../../../tools/restore-rehearsal/README.md)
at `c49ba2c` showed a restored peer serving forgotten metadata before
reconciliation. It still checks the older source identity on purpose.
This follow-up adds an opt-in path for a host that knows it is recovering
a backup. The normal `FederationImporter::open` interface and its local
read semantics remain available to existing active-store callers.

## Host sequence

1. Before exposing the restored directory, select
   `FederationImporter::open_recovering` with the receiver's identity,
   expected owner identity and one scope from trusted host configuration.
   Keep the directory isolated with a single writer. The returned
   [recovery handle](../../../../../crates/abi-wdbx/src/v3/federation/importer/recovery.rs)
   exposes import, bounded import and a checked view. It offers no raw reader.
2. Obtain the current bundle and request a borrowed `RestorePoint` from
   the live owner's `FederationExporter::restore_point`. The owner checks
   its existing export grant for the destination, latest checkpoint for
   this scope, published bundle digest and current deletion log. A newer
   deletion requires a fresh export even when the checkpoint number has
   not advanced. The host must obtain this live owner independently of
   the restored files.
3. Use the recovery handle's `import` or `import_limited` with the
   current peer directory and trust store. Existing federation admission
   checks remain in force. A partial import can resume after reopen.
4. Request `reconciled_view` with current enrollment, grants and the
   owner position. Missing evidence, a different binding, stale state
   or revoked trust withholds the view. Each request loads durable state
   again, runs existing bundle, peer, trust and ancestry checks and
   verifies the completed checkpoint, accepted digest, watermark, actual
   tombstones and record identities. Refusal never triggers a fallback
   to the ordinary active-store interface.
5. Use `served_record` or `served_records` on the borrowed view. Only
   records matching the current owner bundle and the restored ledger
   are eligible. The result excludes forgotten records and older rows
   omitted from the bundle. A delta bundle therefore exposes a subset.
   End the borrow before updating grants or importing the next checkpoint.

A host with an unavailable current owner must leave the restore isolated.
The API assumes one live owner writer and one receiver writer per namespace.
It does not establish independent freshness for a second stale copy of the
owner, provide a network protocol or discover a restore automatically.
The existing progress counters are per origin. A later checkpoint from
another scope cannot authorize a read of the selected scope. In ambiguous
cases the host needs a new authorized bundle for that scope.

## Reproduction and observations

Run from WDBX using the pinned Rust toolchain, an isolated target and a
single build job. The fixtures create temporary synthetic stores.

```sh
cargo test --locked --offline -p abi-wdbx --test v3_federation < /dev/null
python3 tools/check_completion.py
python3 tools/check_completion_execution.py
```

The initial federation suite passed 17 tests. The subsequent suite passed
22, including [five recovery tests](../../../../../crates/abi-wdbx/tests/v3_federation/restore.rs).

| Test | Observed result |
|---|---|
| `old_backup_stays_closed_during_interruption_then_serves_only_current_survivors` | A current backup matched its owner. After a deletion the raw control still showed stale metadata. Missing owner evidence, the old backup and partial import all withheld the new view. Authorized resume and two reopens preserved the original receipts. Both checked reads excluded the deleted record and an omitted older record while retaining three current records. |
| `checkpoint_and_watermark_must_advance_independently` | A newer checkpoint invalidated the old position while the watermark stayed fixed. A deletion then invalidated the latest export while its checkpoint stayed fixed. |
| `current_reads_recheck_live_trust_and_bound_identities` | Another destination, changed owner or origin, missing enrollment, narrower grant and revoked trust were refused. Read refusals left the durable files unchanged. |
| `mixed_scopes_and_other_scope_progress_cannot_supply_a_view` | Mixed-scope export failed. The restore refused the wrong scope. A higher checkpoint applied in another scope did not release the old view. |
| `later_checkpoint_sidecar_cannot_stand_in_for_missing_deletions` | A newer state file paired with an older ledger remained unavailable across two opens. The reader preserved those files for reconciliation. |

## Review of live source identities

The execution verifier first reported exactly six references to
`importer.rs` and two to `exporter.rs` out of date. The coordinating
reviewer independently checked the prior and current digests, affected
locations and extracted validation code before the following updates.
Paths are under `crates/abi-wdbx/src/v3/federation/`.

| Source | Prior SHA-256 | Reviewed SHA-256 |
|---|---|---|
| `importer.rs` | `1dbfe7955fe2682ef7636a3926db267f4b320d60c2e3d083d64654eaade74dbf` | `3e0936e7a9ec10173b8a813a588d6de01e66caacdb25fb5a638b5ed1da1bfd99` |
| `exporter.rs` | `8381abc810a0c082cb6e1fea96d6385694a819334c5f22b342c730de7dca16ca` | `2a8eaf9b620ee562bef46eebabd1ac93f9705ed9f95595fc958f9bbb10d75908` |

G07, P06.02 and P06.03 changed only the first implementation and
inspected reference digest for the importer. P06.02 also changed the
second implementation and inspected reference digest for the exporter.
The importer shares a read-only validation step with the existing import
path and adds `importer/recovery.rs`. The exporter shares its existing
destination checks with the owner position constructor. `origin.rs`
locates the latest bound checkpoint for the scope. `mod.rs` exposes the
new types. No contract, registry disposition, policy, historical receipt,
catalog or conformance result was changed. Both validators passed with
all 163 requirements still open at C0 and qualification unknown.

The revised register SHA-256 is
`57ec93fa8077833886b6f5a73b90f3394d365fe1c7020987c746dd39e54274c2`.
The historical [local gap packet](../2026-12-20-review/README.md) remains
specific to its reviewed commits. These checks concern local federation
metadata only. They do not establish individual-member erasure, removal
of backups, key destruction, external consumer adoption or release status.
