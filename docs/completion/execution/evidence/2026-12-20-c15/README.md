# C15 retained copies in two synthetic local stores

The [integration test](../../../../../specimen-studio/native/specimen-core/tests/retained_copies.rs)
found the corrected fact in historical documents, a tombstone, an archive
and a detached workspace after it disappeared from active search. It also
found the old consumer value in a migration backup after a later correction.
These are separate fixtures. Studio does not create the migration backup.

This narrows the [earlier C15 inventory question](../2026-12-20-review/README.md#c15-assign-each-retained-copy-to-an-owner).
C15 here is the ABI handoff identifier. The tests do not advance a WDBX
qualification, implement member erasure or assert physical deletion.

## What the observer can see

Fixture setup creates fresh temporary directories and synthetic values. There
is no path input for an existing store. After all writers close, each observer
compares the complete set of relative paths, including empty directories, and
every regular file's exact bytes before and after inspection. Links and special
files fail the comparison. Access timestamps are outside the comparison.
Only counts, local episode sequences and observation states reach the report.

The Studio reader uses [read_v2_root](../../../../../crates/abi-wdbx/src/v2.rs)
on generated plaintext data. Studio's own `Store::open_read_only` still
initializes directories and opens a v2 writer lease. No Studio, episode or
outbox writer is opened during observation. The consumer reader uses
[migration_status and open_versioned_read_only](../../../../../crates/abi-wdbx/src/v2/lifecycle.rs).
The fixtures are closed and isolated, so these checks do not establish an
atomic view across concurrent writers.

## Measured copies and ownership

| Synthetic storage owner | Source binding | Observed result |
| --- | --- | --- |
| Personal profile | Edit sequences 2 and 3 | The correction points to the prior edit. Four versioned documents match four content-addressed blobs, including the superseded and corrected values. |
| Personal profile | Current edit 4 and forget 5 | The forget targets edit 3. The corrected node is retained whole in one Studio tombstone and one matching journal row. The episode ledger has five lines and neither synthetic value appears there literally. |
| Active index | Current document | One persisted native entry ID survives. The removed entry ID is absent. After reopening, both old and corrected search terms miss, the unrelated fact survives, and pre-change and interrupted jobs are stale. A separate subject still sees its own fact. Cross-owner reads are refused. |
| Export owner | Archive made at revision 3 before forget | The single ZIP manifest matches the entire earlier snapshot. Treating it as the current snapshot yields `inconsistent`. A truncated archive also yields `inconsistent`. |
| Detached import owner | Independent pre-forget import | The recovery file is byte-identical to the export. The detached snapshot still contains the corrected document and two native entry IDs. It was never installed over the active profile or admitted as a reconciled restore. |
| Unavailable copy owner | Missing named export | Observation returns `unknown`. A missing raw store refuses the read without creating a directory. Absence of a local file cannot certify deletion elsewhere. |
| Versioned consumer | Generated v1 checkpoint and migration | All five source objects remain byte-identical to the five backup objects. The backup still reads the original value and original vector. |
| Versioned consumer | Active v2 generation | Two segment files, two journal files and three heads remained. The first segment matched its original bytes. The latest covered the current frontier. The preferred value changed while both values remained. |
| Consumer search projection | Two stored vectors | The eligibility predicate returned only the surviving candidate. An unfiltered search still found the closer excluded vector. This exercises the view, without granting a permission or ordering any deletion. |

These are overlapping representations. Summing the rows would double-count
logical records. The test observes persisted Studio IDs and checks term-search
behavior through the existing host after reopening. It does not claim a disk
file for an in-memory index or job.

## Repeat

From `specimen-studio/`, set `TAG` to the current coordination tag and
`PROFILE` to a new private test directory. The tests create disposable children.

```sh
crew run "$TAG" -- nice -n 12 env CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true \
  bash -euc '
    test "$1" = --profile && test -d "$2"
    export TMPDIR="$2/"
    sh scripts/pinned-cargo.sh test --offline --locked -p specimen-core \
      --test retained_copies -- --nocapture --test-threads=1
  ' retained --profile "$PROFILE"
```

The two `c15-local-v1` JSON objects are emitted after the byte comparisons
and behavioral assertions pass. The 2026-12-20 local run used production
source at `930d0860215b6e6c288f5f9b2ef387c7ae471ca0` and test SHA-256
`3e2ac49fcb2afec97addc5639b656938dc6ea3559a8c8e383689489bb629427d`.
The ABI-facing crate tree remained `9a2e67e7639b12fe392e349a7e5c944d80136100`.

| Local crew log | Result |
| --- | --- |
| `20261220-061404-88986.log` and `20261220-061555-95225.log` | Both focused tests passed twice with matching observation states. |
| `20261220-061416-89164.log` | File formatting and focused Clippy with warnings denied passed. |
| `20261220-061436-90157.log` | Native suite passed 400 tests. GPU parity was skipped because it requires qualified hardware. |
| `20261220-061536-94533.log` | Browser gate passed 247 tests and built the app. |

The Rust symbol-strip warning, dependency future-compatibility warning and
browser route-classification warning remain. No desktop UI was launched.

## Outstanding ownership

Retention deadlines, holds, redaction requests and consumer acknowledgements
are **unobserved** in these fixtures. The [episode lifecycle](../../../../../crates/abi-wdbx/src/v3/episode/store/deletion.rs)
records requests for derived copies. It cannot certify what a consumer removed.
ABI, Abbey and external operators still owe scoped receipts for their own
summaries, histories, outboxes, replicas, off-device backups and training
derivatives. Earlier generations outside the generated roots, independent
restore admission, resumable C16 work and physical cleanup remain separate.
