# WDBX status

Kept current at each `done` line in the shared coordination LOG.

## Current state

- Plan: `docs/plans/2026-11-23-wdbx-completion.md`. Phases W1–W6 are committed on `main` (`4232d95` through `6d2e71d`).
- Follow-up: encrypted `put_blocks_batch` makes its sealed blobs and keys durable with one device flush per batch (`fsutil::DurableWrites`). Requested by abbey-hub for chat-history imports.
- Gate: `./check.sh` passes at the commit that adds this file (see its LOG `done` line for the observed result). Not pushed; there is no remote.
- Coverage and known gaps: `docs/SPEC-COVERAGE.md`. Benchmarks: `docs/BENCHMARKS.md` (regenerated at `e600c83`, before the batch change).

## Next steps

1. Regenerate `docs/BENCHMARKS.md` on a quiet machine (`wdbx bench --usl --out-doc docs/BENCHMARKS.md`). The current exact-search figures were taken while other builds ran.
2. Optional items from the "Not implemented" list in `docs/SPEC-COVERAGE.md`, such as a parallel HNSW build or a persistent token replay cache, only when a consumer needs them.

## Blocked on Donald

- Nothing.
