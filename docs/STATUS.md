# WDBX status

Kept current by the session that owns the repository. The coordinator reads this file for `~/sources/WORK-BOARD.md`.

Numbers are tagged: ● measured by the session that wrote the line, on this machine, at the commit named; ◆ copied from a log, commit message or generated document.

## What WDBX is

WDBX (Wide Distributed Block Exchange) is a memory store for agents, written in Rust and licensed `MIT OR Apache-2.0`. It keeps episodes as signed blocks and answers "what do I know that is like this, and can I trust it?".

- **A block** is one remembered episode: text, an optional embedding, the action taken, the predicted and observed outcome, and provenance (who wrote it, with which model and policy, derived from which parents). Each block is encoded as canonical CBOR, hashed with SHA-256 and signed with Ed25519.
- **The log is the database.** Every change is a record in a hash-chained, CRC-checked write-ahead log with one writer per store. Indexes, snapshots and the HNSW graph are rebuilt from it and checked against it by `verify`. Rewinds append a signed record; history is never truncated.
- **Search** is exact cosine or L2 over sharded vectors, or approximate through HNSW. **Retrieval** reranks the candidates with seven evidence terms (regime, outcome utility, provenance, reuse risk, staleness, version and constraint drift) and drops any block whose signature, digest or key is invalid. A valid signature proves origin, not truth, so contradicted blocks stay visible with their evidence.
- **Retention:** `Encrypted` blocks seal their text under a per-block key, and `crypto_erase` destroys that key crash-safely.
- **Three ways in:** the `wdbx` library (`Db`, or the async `WdbxStore` trait), the `wdbx` command line on a local store, and the `wdbxd` daemon (gRPC on a Unix socket for the owning user, or loopback TCP with signed per-request tokens) with `wdbx-client`. A second `wdbxd` can follow a leader as a read-only replica.
- **Where it sits:** WDBX is the memory and provenance layer. ABI (`../abi`) and Abbey (`../abbey`) depend on these crates by path, so public API changes here must stay additive.

It is not a distributed database yet: there is no failover, consensus or TLS, and replicas cannot decrypt sealed text. `docs/SPEC-COVERAGE.md` lists what is and is not implemented.

Five crates, about 15,700 lines of Rust ●: `wdbx` (core), `wdbx-proto` (gRPC types), `wdbx-server` (`wdbxd`), `wdbx-client`, `wdbx-cli` (`wdbx`).

## Current state (2026-11-24, branch `task/wdbx-finish`)

Owner: `claude wdbx/e53d1fda`, on Donald's "Finish wdbx" brief. Work is on branch `task/wdbx-finish` in the single checkout, five commits ahead of `main` (`ae8c170`) plus one docs commit. Nothing is pushed; there is no remote. Plan: `docs/plans/2026-11-23-wdbx-completion.md` (W1–W6, all on `main` ◆ from the previous owner's LOG `done` line).

It builds, the gate passes, and the README quickstart runs as written.

- **Gate** `./check.sh` (fmt, clippy `-D warnings`, tests, release build): rc=0 at `ebb49e1` and again on the docs commit, 92 passed, 0 failed, 3 ignored ●. Baseline at `ae8c170` before any change: rc=0, 84 passed ●.
- **Long tests** `cargo test --workspace --release --locked -- --ignored`: rc=0, 3 passed at `2ebcff5` ● (power-loss sweep over every byte of the WAL tail, 83 s; HNSW recall on 10,000 × 384; encrypted batch of 200 blocks in 249 ms, with the machine at load average 48 or more. The earlier quiet-machine figure was 0.10–0.14 s ◆).
- **Known weakness of the gate:** two tests assert wall-clock bounds (`durability::sequential_encrypted_put_scales` under 60 s, `integration::sequential_single_put_scales_without_quadratic_stall` under 10 s). They passed in seven gates and failed three times on a docs-only diff while the load average was 76 to 333 ● (179 s, 42.7 s and 12.4 s). Run alone, the integration one takes 3.3 to 3.7 s ●. They measure contention as well as the code; I left them unchanged.
- **README quickstart**: `crates/wdbx-cli/tests/readme_quickstart.rs` runs the README block on every gate ●. Also run by hand against `target/release/wdbx`: exit 0 ●.
- **README daemon commands**, run by hand against the release binaries at `ebb49e1` ●: `wdbxd` on a Unix socket (mode 0600), `token keygen` (key mode 600), `token authorize` and `list`, `replication-key`, a replica that followed the leader to `head_seq=1`, `wdbxd --listen 127.0.0.1:47878`, and SIGTERM exit status 0 for all three daemons. No test automates the binaries' flags; the same code paths are covered in-process by `crates/wdbx-client/tests/`.

Commits on `task/wdbx-finish`, each gated before it was made:

| Commit | What | Why |
|---|---|---|
| `f18972e` | `wdbx search` | The CLI could write and verify a store but not query it. |
| `56b0907` | README quickstart and the test that runs it | The README had no quickstart. |
| `2ebcff5` | `wdbxd` accepts requests up to 256 MiB | A 1,500-block × 384-d batch (6,258,398 bytes ●) hit tonic's 4 MiB default. E2E finding T2-F01-01. |
| `88ce3a6` | Key files given as a bare file name are written | `wdbx token keygen --out client.key`, as the README shows it, failed with "No such file or directory" ●. |
| `ebb49e1` | CLI read commands work on a stopped replica's directory | `wdbx stats` and `verify` on a replica failed with a library hint ●. |

API and dependencies: no dependency or `Cargo.lock` change. One additive public function, `wdbx::replica::ReplicaConfig::load`. No existing type or signature changed, so `../abi` and `../abbey` build unchanged.

The other five open wdbx findings from the cross-repo e2e suite (`~/sources/repos/.work/e2e-suite`, 17/20 on each tier ◆) are harness expectations, not WDBX defects: T1-F01-01/02 and T2-F01-02/03 send drafts without `created_at_utc_ms` or `monotonic_time_range`, which a `BlockDraft` requires; T1-F04-05 expects TCP `Health` without a token, which W4 forbids by design. The harness owner (`antigravity abbey-v1/e94eb9e3`) has been told in the LOG.

Benchmarks in `docs/BENCHMARKS.md` are from `e600c83` ◆ and were not regenerated: the machine ran at load average 48 to 148 ● all session, so new figures would be noise.

## Next steps

1. Fast-forward `task/wdbx-finish` into `main` once Donald agrees (see below). It is a plain fast-forward; nothing on `main` has moved.
2. Regenerate `docs/BENCHMARKS.md` on a quiet machine: `./target/release/wdbx bench --usl --out-doc docs/BENCHMARKS.md`. About 5 minutes; it builds a 100,000 × 384 HNSW graph.
3. Optional, only when a consumer needs them (from "Not implemented" in `docs/SPEC-COVERAGE.md`): evidence-weighted `retrieve` from the CLI, a persistent token replay cache, parallel HNSW build, shipping sealed-text keys to replicas, TLS and failover. The last three change the architecture and need Donald's decision first.

## Blocked on Donald

Nothing blocks the work that was asked for. Two decisions are yours:

1. **Merge.** May `task/wdbx-finish` be fast-forwarded into `main`? Until it is, the abi and abbey sessions build against `main` at `ae8c170` and do not get the 4 MiB batch fix. I have not merged it.
2. **Disk.** `wdbx/target` is 3 GiB and the volume had 12 GiB free at 02:28 ●. Once the branch is merged and nobody is building, `target/` can be deleted; the next gate then starts cold (about 8 minutes with one build job ●).
