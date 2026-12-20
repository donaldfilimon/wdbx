# Local profile isolation and recovery checks

This is a subsequent observation on the opt-in host API introduced in
`9fcdf91`. The [earlier report](personal-memory.md) and its data refer to
that earlier implementation. This change adds search jobs and a term index
to `specimen_core::personal`. It preserves the trusted-host boundary and
does not change the default Studio application or the substrate.

## Search and cancellation

`PersonalMemory::search` accepts a host-provided owner, literal text and a
result limit. All case-insensitive alphanumeric terms must appear in the
same active record's key or value. Results are ordered by the original key.
The implementation limits queries to 2,000 bytes and results to 1–100.
It returns borrowed active facts. Authorization to run actions remains
separate from access to remembered data.

A host may instead call `prepare_search`, queue the opaque handle and call
`run_search` once. `cancel_search` uses the same owner and projection checks.
The handle contains no result records. A weak scheduler reference ties it
to this specific projection, including when the logical revision has not
changed. Rebuild, correction, forget and close/reopen retire the old index
and scheduler. The index comes from reconciled document bytes only.

The coordinating reviewer identified a race between cancellation and job
registration. The scheduler can evict an early cancellation after other
unrelated cancellations arrive. A job now remembers its own cancellation,
checks it after registration, and serializes completion with cancellation
while the scheduler permit is held. This also covers an empty result.

## Observed synthetic behavior

From `specimen-studio/`, the following focused tests passed with Rust
1.99.1 on the local Mac.

- `sh scripts/pinned-cargo.sh test --locked -p specimen-core --lib --test personal_search --test personal`
  passed 16 library cases and two integration suites of seven cases each.
  One GPU-only case was ignored.
- Existing and new tests exercise wrong-tenant and wrong-user reads,
  searches, cancellation and dispatch. They also check the same owner and
  zero revision in different roots, and the same logical key and identical
  value deleted and learned again. The new record has its own ID. Old
  references, revision tokens and pending searches cannot remove it.
- A waiting job test holds the state permit, observes registration, checks
  that a peer cannot cancel the job, cancels as its owner and verifies
  permit release. Deterministic cut points cover 65 unrelated cancellations
  after a pre-registration cancellation, cancellation between an empty
  lookup and publication, and cancellation of an already completed ticket.
- A test substitutes another synthetic user's blob for a required local
  blob. Rebuild, both cached reads, search and reopen reject the mismatch.
  The other profile continues to work. Restoring the committed bytes permits
  a clean reopen and never revives the queued job.
- A separate test commits an actual canonical correction and stops before
  publishing the snapshot, journal or content. Reopen reports
  `ProjectionGap`, keeps both ledger episodes, and allows an unrelated
  profile to work. This deterministic storage cut does not simulate a
  physical power loss.
- The full `bun run test:native` gate passed 382 tests with one qualified-GPU
  skip. `bun run check` passed 231 browser tests and the build. The core
  formatter and focused Clippy with warnings denied passed. Browser results
  are regression checks for an unchanged implementation. Browser personal
  profile support remains unverified.

| Current source under `specimen-studio/native/specimen-core/` | SHA-256 |
|---|---|
| `src/personal.rs` | `1236997983960b4f2a7fdc1b9034e2d206664418ed9f6f35e93d8a28625e8980` |
| `src/personal/search.rs` | `342b7bb40d006410d230da21ed0146f4742329d5a2023e48ac8cded71e5f5f5c` |
| `tests/personal_search.rs` | `e6e1880d5169fd3e384f3f56fd77a785652688205fa88490e765b4c0868075d3` |

## Recheck the reviewed revision

Use Python 3.11 or later in the canonical WDBX checkout. Obtain the full
reviewed commit ID from the independent reviewer and pass it as
`REVIEWED_REVISION`. The checker is intentionally specific to this
execution, beginning at `ba4eca7` and ending at the reviewed direct child
of `cd64bae`. It is separate from ongoing CI and the qualification register.

```sh
python3 docs/completion/execution/evidence/2026-12-20-studio/check-profile-scope.py "$REVIEWED_REVISION"
bash tools/check_rust_sizes.sh
python3 tools/check_completion.py
python3 tools/check_completion_execution.py
```

The checker verifies the expected branch, worktree and revision, explicit
reviewed path lists, protected CPU file, two workspaces, three local path
edges and lockfile source identity. Its negative controls exercise an extra
runtime file, a missing reviewed path, a changed workspace, a newly pinned
local package and a replaced dependency. It checks no live data and performs
no write. A clean diff cannot prove absence of prior external actions.
G01, G02 and G12 remain ongoing controls on every future revision.

## Independent review still required

A separate reviewer should obtain the exact commit from the owner, inspect
both profile changes and the five latest paths, run the commands above,
and exercise the refusal, interruption, swapped-content and cancellation
tests with fresh disposable profiles. Review should distinguish host identity
from client input, and active data removal from destruction of retained
history. The underlying adapter remains unsigned, single-writer and scoped by
a dedicated local directory. This evidence does not qualify network identity,
all external caches and jobs, shared service access, old backups, multiple
hosts, physical erasure or per-object key destruction. All frozen G and CH
qualification statuses remain unchanged.
