# G05 local profile observations on 2026-12-20 UTC

This change starts at `005ee974da790347bc0d7a92220f9fe213483a5f`.
It adds an opt-in local API under `specimen_core::personal`. The existing
desktop workspace, browser, TUI, ABI consumers and substrate are unchanged.
G05 remains an open C0 local gap.

## What a host can do

The runnable Rust example at the top of
`specimen-studio/native/specimen-core/src/personal.rs` creates a disposable
profile, remembers a preference, corrects it, forgets it and checks the
active view after reopening. Each caller supplies a stable tenant and subject
from its own authentication system. Both identifiers must be nonzero. The
host controls the storage root and is responsible for authenticating the actor.
An arbitrary client must never choose these identifiers.

- Each owner has a distinct local directory, writer lock, canonical guild
  scope, document, content blobs and in-memory indexes by key and node.
  The actor check precedes lookup. The host receives bounded literal data.
  Remembering a fact does not authorize an action.
- An edit needs a revision tied to its owner, snapshot version and last
  admitted document episode. A correction keeps the fact reference. A
  removed reference cannot address a newly learned fact with the same key.
- A read after reopening depends on a complete ledger rebuild, matching
  document and tombstones, and an owner marker that agrees with the host.
  A failed reconciliation blocks both read paths. Cancellation is checked
  before committing. A successful commit still reconciles if a cancellation
  arrives after that boundary.
- The ledger records whole-document supersessions. Adding an unrelated fact
  may supersede the previous document too. Forgetting a fact removes the
  node from active views and records the previous document's forget episode.
  The API reserves projection capacity for subsequent removals.

## Direct synthetic checks

The seven cases in `native/specimen-core/tests/personal.rs` exercise correction
and close/reopen, stale replay, other users and tenants, cancellation, rejected
sigils and invalid identities, missing content, explicit relearning, owner
mismatch on disk, and exclusive same-owner writers. The missing-content case
temporarily detaches a fixture blob. Both read paths fail, reopening fails,
and restoring the matching bytes makes a later reopen succeed. Another owner
can write while the first owner's lock is held.

Three unit fixtures in `src/personal.rs` separate refusal from divergence.

- A disabled learning policy causes a definite preflight refusal in a
  personal profile. The host receives `AdmissionRefused` and retains its draft.
  The prior snapshot and ledger bytes are unchanged. Reopening reads the
  prior value and an explicit caller retry under a permitting policy succeeds.
- The existing general Studio store may advance a local draft when a canonical
  decision refuses it. A profile with that discrepancy returns `ProjectionGap`
  from key and reference lookups, rebuild and reopen. A different profile
  remains usable.
- In a synthetic budget of two tokens, the initial edit consumes one. A
  later document edit and forget both pass independent preflight. At commit
  the document edit receives the last token, and the forget is refused.
  The journal keeps the successful receipt, tombstone agreement fails, and
  access remains unavailable after reopening. This case demonstrates a
  partial commit. It does not establish atomic recovery across stores.

The coordinating reviewer inspected the scope and revision checks, writer
exclusion, ledger reconciliation, cache invalidation and the distinct
preflight and commit paths. The existing adapter still makes both decisions.
The personal mode is opt-in. Recovery requires reconciling the admitted
ledger, journal, matching blobs and tombstones. Until they agree the host
must withhold reads and preserve both the existing history and any rejected
draft. Replaying the rejected edit or rolling back an erasure is unsafe.

## Measured source identities

Paths below start at `specimen-studio/native/specimen-core/`.

| Source | SHA-256 |
|---|---|
| `src/lib.rs` | `9226782b2bd060314391671b0ba6dfdc3867dde85de78ea2ae90b02c91fc6570` |
| `src/personal.rs` | `bb9710efa419aaa63e61cb83a63d77204241a2bb256649922eb9c5332e344cdb` |
| `tests/personal.rs` | `352438fcf6c8448f1d3843d0d2d69d496bf763f1fe6a785c286ed3763e0278f5` |
| `src/persistence.rs` | `05491b40c06075da7ac7c9820b9538eb8b6150e1acb44fde0fe9d853adb63698` |
| `src/persistence/canonical.rs` | `a4a5a45797fe8307a642fb1874ca9947ac98f5a7bb04093799f20c79f9a415a8` |

The review confirmed both persistence digests before their current
references were updated. A recursive comparison against `005ee97` found
only ten SHA-256 fields for `persistence.rs` and two for
`persistence/canonical.rs`. Six fields were inspected references and six
were implementation references across six candidate rows. All status,
disposition, qualification, test-result and blocker fields are unchanged.
The resulting register digest is
`bff7da1b48a6fbd0b049059be5e326b0a607e05c8e28b64d14cea96a03b861bb`.

From Studio, `sh scripts/pinned-cargo.sh test --locked -p specimen-core --lib --test canonical_store --test personal`
passed 14 library cases, ten canonical store cases and seven personal integration cases. One GPU-only
case was ignored. The module example also executed under `bun run test:native`,
which passed 372 tests overall with that same qualified-GPU skip.
`bun run check` passed 230 browser tests and the build. The browser result
covers the unchanged browser suite. It does not indicate browser profile support.
Core formatting and focused Clippy with warnings denied passed.

From the repository root, the completion and execution validators passed.
The corresponding unittest suites passed 37 and 33 cases, respectively.
The historical receipts, source catalogs and frozen criteria are unchanged.
The separate substrate gate `bash tools/check.sh` passed with Rust 1.99.1,
including 1,244 Rust tests and three Python witness suites with 52, 28 and
16 passing cases. The gate excludes the Studio workspace. Existing
documentation and pedantic Clippy warnings remain in that gate.

## Remaining boundaries

`crates/abi-wdbx/src/v3/episode/store/authority.rs` and
`query/project.rs` enforce guild authority and a member-class filter. A member
bit carries no individual principal binding. The native canonical adapter
still sets `member_scoped` to false, so the opt-in path isolates users with
separate local stores and scopes. The default Studio scope is still
`studio_workspace`. The host library supplies no network identity service,
cross-host enforcement, authentication upgrade or shared-store migration.

The substrate's `deletion.rs` records requests for derived-copy redaction
and object-key destruction. Historical content blobs and full Studio
tombstones may still contain earlier text. No key destruction or physical
erasure was attempted. Shared background jobs, exports, backups, external
caches, restored older profiles, multi-host replicas and deployed consumers
still need separate evidence. The dedicated profile uses the existing
single-writer unsigned adapter and its bounded projection.
