# WDBX status

## Main integration on 2026-12-01

Source `6fc9031` adds byte-identical overlap handling for replica retries and read-only key registry loading for ABI audit verification. Source `da3f727` fences further writes and flushes after an ambiguous WAL I/O failure until the database is reopened. The pinned gate and all three locked release-only tests passed at `da3f727`. The optional quorum overlay still needs review and rebasing before integration.

[Integration plan](plans/2026-12-01-main-integration.md)

Kept current by the session that owns the repository. The coordinator reads this file for `~/sources/WORK-BOARD.md`. For picking the work up, start with `HANDOFF.md` at the repo root: commits, measured results, the ordered list of what is left, resume commands and open questions.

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

Five crates, about 16,600 lines of Rust including tests ● (`wc -l` over `crates/*/{src,tests,benches}`): `wdbx` (core), `wdbx-proto` (gRPC types), `wdbx-server` (`wdbxd`), `wdbx-client`, `wdbx-cli` (`wdbx`).

## Verification on 2026-11-25

- Full workspace gate passed on the tree committed as `5096fa4`: 121 tests
  passed, zero failed, and three were ignored. The release build passed.
- The shared end-to-end harness passed all 20 Tier 1 cases and all 20 Tier 2 cases
  across persistence, recovery, concurrent reads and writes, pattern tables,
  lineage, signed records, and rewinds.
- The Tier 1 benchmark met the 50 ms p99 limit for 100,000 384-dimensional
  vectors over eight shards.

### Ignored release tests on 2026-11-25

The separate offline, locked release run at `be7db20` finished in 75.43 seconds,
including compilation, with three passes, zero failures, and zero ignored.
The run used Rust 1.100.0 and one test thread. The before and after input manifests match
byte for byte, and the source has no code differences from the gated `5096fa4`
tree. [Receipt](../../../scratch/wdbx-ignored-release-_pv1203b/result.json) · [Cargo log](../../../scratch/wdbx-ignored-release-_pv1203b/cargo.log) · [Inputs before](../../../scratch/wdbx-ignored-release-_pv1203b/inputs-before.json) · [Inputs after](../../../scratch/wdbx-ignored-release-_pv1203b/inputs-after.json)

| Test | Purpose | Time |
|---|---|---:|
| HNSW recall | Requires cosine recall@10 of at least 0.95 on 10,000 vectors with 384 dimensions and 100 queries. | 3.84 s |
| Encrypted batch timing | Successfully imports 200 encrypted blocks under both tested fsync policies. The batch writes took 61.00 ms with `Always` and 54.95 ms with `Never`. | 0.21 s |
| WAL tail recovery | Cuts the test WAL at every byte in a tail window of up to 2,800 bytes, then checks recovered state and integrity at each cut. | 25.68 s |

## Current state (2026-11-24, handoff)

Last owner: `claude wdbx/e53d1fda` (Donald's "Finish wdbx" brief, then three full-send passes), claim released. The checkout is on local `main`; `task/wdbx-finish` points at the same commit. Nothing is pushed; there is no remote. The tree is clean.

It builds, the gate passes, and the README quickstart runs as written.

- **Gate** `./check.sh` (fmt `--check`, clippy `-D warnings`, all tests, release build): rc=0, 113 passed, 0 failed, 3 ignored ● on the final tree. Baseline at `ae8c170`: rc=0, 84 passed ●. Every commit was gated before it was made except `545dac3`, which fails one clippy lint and is fixed by `7ba6c95`.
- **Long tests** (`--ignored`: power-loss sweep, HNSW recall on 10,000 × 384, encrypted batch timing): rc=0, 3 passed ● in the last two `fullsend.py verify` runs (tree of `afae932`).
- **Ledger** `.full-send/LEDGER.md`: R1–R19 done; improvements I1–I9 and I11 done, I10 rejected (a mistaken placeholder). `fullsend.py mode` answers IMPROVE.
- **README quickstart** runs on every gate (`crates/wdbx-cli/tests/readme_quickstart.rs`) ●. The `wdbxd` binary is tested by `crates/wdbx-server/tests/wdbxd.rs` ●.
- **Benchmarks** (`docs/BENCHMARKS.md`, at `9b3163a`, load average 5–6 ●): 100,000 × 384 exact search 233 QPS (1 shard) to 508 QPS (10 shards), HNSW `ef=64` 2,125 QPS at recall@10 0.946, poison bench 0 invalid blocks accepted.
- **API**: additive only — `ReplicaConfig::load`, `Db::last_checkpoint_error`, `checkpoint::load_latest_checkpoint_where`. No dependency or `Cargo.lock` change.
- **Dependents**: As of November 24, `../abi` had reported green against WDBX `ed9a6a3` ◆. The [handoff](../HANDOFF.md#verification-on-2026-11-25) records the November 25 ABI and Abbey source pins.

The full commit list with one line each is in `HANDOFF.md` ("Commits, in order"). In short:
- `f18972e`..`441f09f`: the brief and three audit rounds (search command, quickstart, 256 MiB requests, CLI hardening, daemon test).
- `690b060`..`1098b42`: improvements I1–I5 (checkpoint failure, stale temp blobs, `dump`, `replication-key`, allowlist lock).
- `5f7a045`..`afae932`: improvements I6–I9 and I11 (one-way key revocation, checkpoint bound to the WAL, approximate search after deletes, shutdown with an open replica stream) and the smoke-test race fix.

## Next steps

In order; details and file locations in `HANDOFF.md` ("What's left").

1. All seven workflow-review defects are fixed (2026-11-24): `e5f787a`, `7914f29`, `ea7309e`, then `1d090eb` (`sample_k` capped at 4096), `1ce536b` (unique temp names), `2d9dd0c` (revoked key ends its open WAL stream), `58f48d4` (only table capacity maps to `TableCapacityExceeded`; other `ResourceExhausted` stays an I/O error). `./check.sh` rc=0 on that tree.
2. ABI and Abbey owners re-gate against any changed WDBX source selected for release. The latest live T3-25 passed independent WDBX Health and Abbey status before failing at the missing aggregate `abbey doctor` command. [T3-25 live receipt](../../../scratch/crossrepo-t3-live-fixed-s6v9q6z8/result.json)
3. Known gate weaknesses: two wall-clock tests fail on an overloaded machine. The checkpoint selection regression test now observes which checkpoint `Db::open` loaded and verifies WAL suffix replay.
4. Low-value items left on purpose, and the e2e harness's contract fixes (harness owner).
5. Optional, only when a consumer needs them: evidence-weighted `retrieve` from the CLI, a persistent token replay cache, a parallel HNSW build. TLS, failover and sealed keys on replicas change the architecture and need Donald first.

## Blocked on Donald

**Flagged 2026-11-24, not acted on (Donald's "SPEC.md conflicts" request).** The request describes a workspace that does not match this repository, and part of it conflicts with an earlier decision, so per its own instruction nothing was changed:

- *Rust 1.85 vs 1.88:* there is no `docs/SPEC.md` (docs are `STATUS.md`, `SPEC-COVERAGE.md`, `BENCHMARKS.md`, `plans/`). The workspace pins `rust-version = "1.100"` (`Cargo.toml`) and `channel = "1.100.0"` (`rust-toolchain.toml`) ●. Nothing pins 1.85, and there is no SIMD fallback path: no `std::arch`/`core::arch`, SIMD or intrinsics code in `crates/` ●. So no feature forces 1.88 and there is nothing to raise or rewrite.
- *Unsafe ban vs FFI:* there is no FFI crate. The five crates are `wdbx`, `wdbx-proto`, `wdbx-server`, `wdbx-client` and `wdbx-cli`, and none of them contains `unsafe`, `extern "C"` or `#[no_mangle]` ●. `[workspace.lints.rust] unsafe_code = "forbid"` is an earlier decision. It is item W1.6 of the plan Donald approved (`docs/plans/2026-11-23-wdbx-completion.md`, `edaff99`), landed in `4232d95`, and `ae8c170` went through `rustix` specifically to keep it. Relaxing it to `deny`, or adding an FFI crate, would reverse that decision and add architecture.
- I checked the other repositories under `~/sources/repos` read-only: none has a `docs/SPEC.md`, a `*ffi*` crate or a 1.85/1.88 pin ●. The request may be meant for a repository that is not on this machine.

Question: which repository and SPEC.md did you mean? If you do want an FFI crate in wdbx, confirm that the W1.6 `forbid` should become `deny` with an exemption for that crate only, and say what the crate should expose.


Nothing blocks the next steps. Open questions (also in `HANDOFF.md`):

1. May `target/` (5.1 GiB ●) be deleted? The next gate then builds cold (about 8 minutes ●).
2. May the `task/wdbx-finish` branch be deleted? It points at `main`.
3. Should `BlockDraft` give `created_at_utc_ms` / `monotonic_time_range` defaults so the e2e harness's short drafts work? Default answer: no, fix the harness.
4. `main` was fast-forwarded locally under "/full-send DO EVERYTHING". To undo it, run `git branch -f main ae8c170` from another branch.
5. Create a private remote and push? Needs your go.
6. TLS, failover, sealed keys on replicas: build any of them?
