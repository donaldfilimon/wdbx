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

Five crates, about 16,100 lines of Rust including tests ● (`wc -l` over `crates/*/{src,tests,benches}`): `wdbx` (core), `wdbx-proto` (gRPC types), `wdbx-server` (`wdbxd`), `wdbx-client`, `wdbx-cli` (`wdbx`).

## Current state (2026-11-24, checkout on `main`; `task/wdbx-finish` points at the same commit)

Owner: `claude wdbx/e53d1fda`, on Donald's "Finish wdbx" brief. Work is on branch `task/wdbx-finish` in the single checkout, ahead of `main` (`ae8c170`) by the commits in the table below. Nothing is pushed; there is no remote. Plan: `docs/plans/2026-11-23-wdbx-completion.md` (W1–W6, all on `main` ◆ from the previous owner's LOG `done` line).

It builds, the gate passes, and the README quickstart runs as written.

- **Gate** `./check.sh` (fmt, clippy `-D warnings`, tests, release build): rc=0 before every commit; after the improve passes it ran 113 passed, 0 failed, 3 ignored ● (see `.full-send/LEDGER.md` for the run). Baseline at `ae8c170` before any change: rc=0, 84 passed ●.
- **Long tests** `cargo test --workspace --release --locked -- --ignored`: rc=0, 3 passed at `2ebcff5` and again at `7a94e06` (ledger R7) ● (power-loss sweep over every byte of the WAL tail, 83 s; HNSW recall on 10,000 × 384; encrypted batch of 200 blocks in 249 ms, with the machine at load average 48 or more. The earlier quiet-machine figure was 0.10–0.14 s ◆).
- **Known weakness of the gate:** two tests assert wall-clock bounds (`durability::sequential_encrypted_put_scales` under 60 s, `integration::sequential_single_put_scales_without_quadratic_stall` under 10 s). They passed in seven gates and failed three times on a docs-only diff while the load average was 76 to 333 ● (179 s, 42.7 s and 12.4 s). Run alone, the integration one takes 3.3 to 3.7 s ●. They measure contention as well as the code; I left them unchanged.
- **README quickstart**: `crates/wdbx-cli/tests/readme_quickstart.rs` runs the README block on every gate ●. Also run by hand against `target/release/wdbx`: exit 0 ●.
- **README daemon commands**, run by hand against the release binaries at `ebb49e1` ●: `wdbxd` on a Unix socket (mode 0600), `token keygen` (key mode 600), `token authorize` and `list`, `replication-key`, a replica that followed the leader to `head_seq=1`, `wdbxd --listen 127.0.0.1:47878`, and SIGTERM exit status 0 for all three daemons. `crates/wdbx-server/tests/wdbxd.rs` now runs the built `wdbxd`: owner-only socket, clean SIGTERM exit, and TCP refusing to start without authorized keys ●. Tokens and replicas are covered in-process by `crates/wdbx-client/tests/`.

Commits on `task/wdbx-finish`, each gated before it was made:

| Commit | What | Why |
|---|---|---|
| `f18972e` | `wdbx search` | The CLI could write and verify a store but not query it. |
| `56b0907` | README quickstart and the test that runs it | The README had no quickstart. |
| `2ebcff5` | `wdbxd` accepts requests up to 256 MiB | A 1,500-block × 384-d batch (6,258,398 bytes ●) hit tonic's 4 MiB default. E2E finding T2-F01-01. |
| `88ce3a6` | Key files given as a bare file name are written | `wdbx token keygen --out client.key`, as the README shows it, failed with "No such file or directory" ●. |
| `ebb49e1` | CLI read commands work on a stopped replica's directory | `wdbx stats` and `verify` on a replica failed with a library hint ●. |
| `9b3163a`, `7a94e06` | Docs; benchmarks regenerated on a quiet machine | |
| `67e2e08` | Read commands on a missing store fail instead of creating one; finite `--vector`; `error: <message>` output; help text for every command | Found by the full-send audit: a mistyped `--data-dir` printed empty hits with exit 0 ●. |
| `5b387d0` | `wdbxd` binary smoke test; doc corrections | Audit: no test ran the daemon binary; the benchmark doc gave a wrong run time. |
| `d6937eb` | Full-send ledger and plan (`.full-send/`, `docs/plans/2026-11-24-full-send.md`) | |
| `58666bd` | `gc` and `rewind` covered by the missing-store test; `verify --from`/`--to` must come together; `Locked` wording | Audit round 2. |
| final code commit of the run | `verify` refuses an empty or past-head range; a directory needs `wal/` and `keys.cbor` to count as a store; every read command tested on a replica directory | Audit round 3: `verify --from 2 --to 1` printed `"ok": true` after checking nothing ●. |
| `2881c67` | Full-send run record (finish) | |
| `690b060` | Improve I1: a failed checkpoint no longer fails a committed write (`Db::last_checkpoint_error`, additive); I2: blob GC collects crash-leftover `*.tmp` files | Fresh bug review: a retry after the false error would write the block twice. |
| `5f7a045` | Improve I6, I7: key revocation is one-way (rotating after a revoke kept the old key revoked; a second revoke cannot clear `compromised` or move the time later) | Workflow review (7 finders, 2 refuting skeptics per finding): revoked-key blocks checked `Valid` again ●. |
| `352fac5` | Improve I8: open loads a checkpoint only if its head hash matches this store's WAL record at its seq | A checkpoint copied from another store was loaded as this store's state ●. |
| `17ea88e` | Improve I9: approximate search widens its beam so deleted nearest nodes cannot starve the result | 0 hits for k=1 with 18 live blocks ●. |
| `545dac3`, `7ba6c95` | Improve I11: `wdbxd` shuts down while a replica's WAL stream is open | Shutdown waited forever ●. `545dac3` was committed with a failing gate (one clippy lint); `7ba6c95` fixes it and passes. |
| `afae932` | The SIGTERM smoke test waits for the socket to become 0600 instead of racing the chmod | It failed in 1 of 4 runs (mode 755 in the documented bind-then-chmod window) ●. |
| `1098b42` | Improve I5: `token authorize`/`revoke` hold a lock on `<allowlist>.lock` while they rewrite the allowlist; `revoke` of an absent key no longer writes the file | 16 concurrent `authorize` calls failed with `File exists` or lost keys, 3 of 3 runs ●. |
| `bf93ef9` | Improve I3: `dump` lists the whole log and rejects bad ranges; I4: `replication-key` refuses a missing store | `dump` stopped at 100 records silently; a mistyped `--data-dir` got a freshly minted key ●. |

API and dependencies: no dependency or `Cargo.lock` change. One additive public function, `wdbx::replica::ReplicaConfig::load`. No existing type or signature changed, so `../abi` and `../abbey` build unchanged.

The other five open wdbx findings from the cross-repo e2e suite (`~/sources/repos/.work/e2e-suite`, 17/20 on each tier ◆) are harness expectations, not WDBX defects: T1-F01-01/02 and T2-F01-02/03 send drafts without `created_at_utc_ms` or `monotonic_time_range`, which a `BlockDraft` requires; T1-F04-05 expects TCP `Health` without a token, which W4 forbids by design. The harness owner (`antigravity abbey-v1/e94eb9e3`) has been told in the LOG.

Benchmarks in `docs/BENCHMARKS.md` were regenerated at `9b3163a` once the machine was quiet (load average 5 to 6 ●): 100,000 × 384 exact search 233 QPS on one shard to 508 QPS on ten, HNSW at `ef=64` 2,125 QPS with recall@10 0.946, poison bench 0 invalid blocks accepted ●.

## Next steps

1. None required. Under "/full-send DO EVERYTHING" local `main` is fast-forwarded to this branch (ledger assumption A2); undo with `git branch -f main ae8c170`.
2. Seven more defects confirmed by the 2026-11-24 workflow review (each survived two refuting skeptics), not fixed in this run because full send takes at most five per pass:
   - `KeyRegistry::load_or_create` does not refuse a group/world-readable `keys.cbor` (it holds the node signing secret); every other secret file is checked.
   - `wdbx-client` maps every gRPC `ResourceExhausted` to `TableCapacityExceeded`, so a message-size error is mislabelled.
   - The server's `Verify` RPC does not validate its range (the CLI now does).
   - Revoking a client key does not end that client's already-open WAL stream.
   - Concurrent `put_blob` of identical bytes can race on the shared `<digest>.tmp` name.
   - `CheckAnomaly`'s `sample_k` from the wire is unbounded (all-pairs cost).
   - `wdbxd --leader-pubkey` without `--replica-of` starts as a writable leader.
3. Optional, only when a consumer needs them (from "Not implemented" in `docs/SPEC-COVERAGE.md`): evidence-weighted `retrieve` from the CLI, a persistent token replay cache, parallel HNSW build, shipping sealed-text keys to replicas, TLS and failover. The last three change the architecture and need Donald's decision first.

## Blocked on Donald

Nothing blocks the work that was asked for. For your information, and one decision:

1. **Merge.** Done locally under "/full-send DO EVERYTHING": `main` fast-forwarded to this branch (not pushed; there is no remote). If you wanted it kept separate, `git branch -f main ae8c170` restores the old `main` with nothing lost.
2. **Disk.** `wdbx/target` is 3 GiB and the volume had 12 GiB free at 02:28 ●. Once the branch is merged and nobody is building, `target/` can be deleted; the next gate then starts cold (about 8 minutes with one build job ●).
