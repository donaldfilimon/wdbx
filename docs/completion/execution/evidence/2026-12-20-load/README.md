# Review before replacing a Studio workspace

The [local inventory](../2026-12-20-c15/README.md) showed that a detached
copy can retain a fact the active workspace no longer returns. An explicit
Studio file load can bring that text back. The updated editor asks before
replacing the active workspace and refuses a changed destination.

## Behavior observed

At `1404bfe23355892e0df5ea7e1bd8a5b91ae37600` a disposable native probe
created an answer at revision 1, corrected it at 2 and removed it at 3.
After reopening, the answer no longer qualified and another answer still
worked. Loading the old file in an independent directory did not affect
the source. Each of four routes refused an expected revision of 1 against
the current 3 with `StaleRevision` and no change to the source.

Explicitly targeting revision 3 accepted the old document as revision 4.
The original answer and unrelated survivor returned on two cold reopens.
The archive bytes, archive path and plain JSON path restored the file's
deletion list or the default empty list. The adapted document replacement
retained the current tombstone. All four preserved the exact prior snapshot
in recovery. This is a user-requested replacement under the
[native persistence profile](../../../../../specimen-studio/NATIVE-RUNTIME-PROFILE.md#24-persistence-and-restoration).
It does not authorize a stale restored peer or alter the opt-in personal
memory API. In a separate deliberate mismatch of synthetic store types,
personal memory refused to open twice with `ProjectionGap`. Another subject
continued to read its own fact. No live profile was opened.

## UI and write boundary

- The [review flow](../../../../../specimen-studio/lib/specimen/replacement.ts)
  stages adapted files, desktop archive bytes, the native path chosen through
  `/loadSpecimen` and reset. Picking a path only selects it. The dialog shows
  the filename and explains that its contents are read at confirmation.
  A cancel discards the request. A retry after a write failure uses the
  original destination. A changed destination requires a fresh review.
- On desktop the editor checks the accepted revision and local editor state
  inside the write queue. The existing native store checks that revision
  again under its lock. The native path reader loads plain JSON with a
  default network. Adapted JSON without a network keeps the current network.
- IndexedDB has no revision counter. The browser captures both stored JSON
  records together and compares them again in the transaction that writes
  the replacement. The check detects changed values at admission. It cannot
  distinguish a change followed by restoration of identical values. The
  editor skips the usual delayed second save for a committed replacement.

## Repeat and evidence

From `specimen-studio/`, use the pinned toolchain and a private, disposable
profile with the current coordination tag. Run the built browser suite
offline. Each replay creates isolated child profiles under the supplied root.

```sh
crew run "$TAG" -- nice -n 12 env CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1 bun run check
crew run "$TAG" -- nice -n 12 env STUDIO_TEST_PROFILE="$PROFILE" bun run test:browser
crew run "$TAG" -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$PROFILE" --replacement
crew run "$TAG" -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$PROFILE" --interrupt
crew run "$TAG" -- nice -n 12 bun tests/persistence.e2e.mjs --profile "$PROFILE" --exchange
```

The [replacement test](../../../../../specimen-studio/tests/replacement.mjs)
uses a real built Chrome page and IndexedDB. Its final scenario simulates
Tauri dispatch. The Rust store probes ran separately without a GUI. The
existing [exchange test](../2026-12-20-workspace-exchange/README.md) uses
the real native adapter. No new desktop package was built or launched.

| Local crew receipt on 2026-12-20 | Observation |
| --- | --- |
| `062341-34030` and `063806-8466` | Disposable Rust probes exercised the four routes before and after the UI work. The personal-store mismatch ran only in the first probe. |
| `063142-66410` | Baseline stopped at the missing explicit Cancel action. |
| `063529-88011` | Eight focused tests passed, including changes while an archive was being read and before queued writes. |
| `063535-92130` | Type checking, lint, browser build and 250 Bun tests passed. |
| `063559-98877` | Chrome workflows, accessibility at three widths, component and usability checks passed. |
| `063640-405` | Native suite passed 400 tests. GPU parity skipped for lack of qualified hardware. |
| `063732-6068` | Cancel, malformed input, document-only and network-only changes, intentional replacement and cold answer passed. Both interruption boundaries retained the prior pair. All 32 paired outputs matched after retry and reopen. |
| `063416-75211` and `063626-99466` | Independent source reference review and both register checks passed with 33 verifier tests. All 163 C0 decisions remain open. |

Only the implementation and inspected SHA-256 references changed for
`native.ts` in P09.02 and `storage.ts` in P09.03. The resulting register
digest is `ae2627cd247e4c5043e7b5189fd5538d68622900b9dc57cfe5d5cc0b76509e0b`.
Historical receipts remain tied to their earlier revisions. Rust symbol
stripping, dependency compatibility and browser route classification still
produced warnings. The results do not establish deletion, production
qualification, or a physical desktop acceptance run.
