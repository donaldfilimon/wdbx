# WDBX handoff

## Main integration on 2026-12-01

Source `6fc9031` adds byte-identical overlap handling for replica retries and read-only key registry loading for ABI audit verification. `./check.sh` passed. The locked release-only run passed recall, encrypted batch timing, and WAL tail recovery. See the integration plan for the remaining same-handle I/O recovery work.

[Integration plan](docs/plans/2026-12-01-main-integration.md)

Written 2026-11-24 by `claude wdbx/e53d1fda` for the next owner. Updated 2026-11-25 with the latest verification. See [project status](docs/STATUS.md) for the full record.

Numbers are tagged: ● measured by this session on this machine at the commit named; ◆ copied from a log, commit message or generated document.

## State in one paragraph

WDBX builds, its full gate passes, and the README quickstart runs as written. Local `main` is at `be7db20` as of November 25. Its source matches the tree gated at `5096fa4`. The repository has no remote. Every requirement in the full-send ledger (`.full-send/LEDGER.md`, R1–R19) is done and every improvement there is done except I10, a placeholder registered by mistake and marked rejected.

### Verification on 2026-11-25

- The full workspace gate at `5096fa4` recorded 121 passing tests, zero failures, and three ignored tests. The release build passed. [Workspace gate](../../scratch/wdbx-checkpoint-gate-20261125.log)
- A separate offline, locked release run at `be7db20` passed all three tests the workspace gate ignored. It covered HNSW recall, encrypted batch timing, and recovery after WAL tail truncation. Cargo exited 0 in 75.43 seconds. The before and after input manifests match byte for byte, and the source matches `5096fa4`. [Release test results](docs/STATUS.md#ignored-release-tests-on-2026-11-25) · [Receipt](../../scratch/wdbx-ignored-release-_pv1203b/result.json)
- The November 25 per-case receipts show 20 of 20 checks passed in each of Tier 1 and Tier 2 across separate runs. The final two Tier 2 receipts cover WAL tampering and malformed CBOR over gRPC. The benchmark met the 50 ms p99 limit on 100,000 384-dimensional vectors across eight shards. [Tier results](docs/STATUS.md#verification-on-2026-11-25) · [WAL tampering receipt](../../scratch/wdbx-tier2-receipts-6vfl_moo/T2-F04-01.json) · [Malformed CBOR receipt](../../scratch/wdbx-tier2-receipts-6vfl_moo/T2-F04-05.json) · [Latency receipt](../../scratch/wdbx-e2e-latency-20261125.log)
- ABI's full gate passed at `94ababc` against the WDBX source committed as `5096fa4`. Abbey's staged worktree checks record the same WDBX source alongside ABI `475364e`. [ABI gate](../../scratch/abi-gate-20261125.log) · [Abbey verification](../abbey/docs/STATUS.md#head-and-gate)

## What's done

The November 24 handoff started from `main` at `ae8c170` (W1–W6 of `docs/plans/2026-11-23-wdbx-completion.md`) and covered the 30 commits `ae8c170..a39b360` plus the original handoff commit.

### Measured results on 2026-11-24

| Check | Result | Where |
|---|---|---|
| `./check.sh` (fmt `--check`, clippy `-D warnings`, all tests, release build) | rc=0, **113 passed, 0 failed, 3 ignored** ● | on the tree of `a371096` (docs-only commits follow it), and again on the commit that adds this file |
| `./check.sh` baseline before this session's work | rc=0, 84 passed ● | `ae8c170` |
| Long tests `cargo test --workspace --release --locked -- --ignored` | rc=0, 3 passed ● (power-loss sweep over every byte of the WAL tail, HNSW recall on 10,000 × 384, encrypted batch timing) | ledger R7, run inside the two `fullsend.py verify` runs below |
| `fullsend.py verify` (all 29 ledger checks) | ok, twice in a row ● | 2026-11-24 08:1x, tree of `afae932` |
| README quickstart | runs as written on every gate ● (`crates/wdbx-cli/tests/readme_quickstart.rs`), and by hand against `target/release/wdbx`, exit 0 ● | |
| `wdbxd` binary | owner-only socket, SIGTERM exit 0, TCP refuses to start without keys ● (`crates/wdbx-server/tests/wdbxd.rs`) | |
| Benchmarks | 100,000 × 384 exact search 233 QPS (1 shard) to 508 QPS (10 shards); HNSW `ef=64` 2,125 QPS at recall@10 0.946; poison bench 0 invalid blocks accepted ● | `docs/BENCHMARKS.md`, generated at `9b3163a`, load average 5–6 |

### Commits, in order

| Commit | What |
|---|---|
| `f18972e` | `wdbx search` CLI subcommand |
| `56b0907` | README quickstart and the test that runs it |
| `2ebcff5` | `wdbxd` accepts requests up to 256 MiB (was tonic's 4 MiB; cross-repo e2e finding T2-F01-01) |
| `88ce3a6` | Key files given as a bare file name (`--out client.key`) are written |
| `ebb49e1` | CLI read commands work on a stopped replica's directory |
| `9b3163a` | `docs/STATUS.md` summary, coverage rows, guide |
| `7a94e06` | `docs/BENCHMARKS.md` regenerated on a quiet machine |
| `67e2e08` | Audit round 1: read commands refuse a missing store, finite `--vector`, `error: <message>` output, help text |
| `5b387d0` | `wdbxd` binary smoke test; doc corrections |
| `d6937eb` | Full-send ledger and plan |
| `58666bd` | Audit round 2: `gc`/`rewind` covered, `verify --from/--to` paired |
| `441f09f` | Audit round 3: verify range checks, store detection, every read command on a replica |
| `2881c67` | Run record (finish) |
| `690b060` | I1: a failed checkpoint no longer fails a committed write (`Db::last_checkpoint_error`); I2: blob GC collects stale `*.tmp` files |
| `bf93ef9` | I3: `dump` lists the whole log and rejects bad ranges; I4: `replication-key` refuses a missing store |
| `2128210`, `ed9a6a3` | Docs; run record |
| `1098b42` | I5: `token authorize`/`revoke` lock the allowlist while rewriting it |
| `072cfb2`, `085fefa` | Run record; docs |
| `5f7a045` | I6, I7: key revocation is one-way |
| `352fac5` | I8: a checkpoint is loaded only if it ends on this store's own WAL |
| `17ea88e` | I9: approximate search returns k live hits after deletes |
| `545dac3` | I11: `wdbxd` shuts down while a replica's WAL stream is open. **This commit alone fails the gate** (one clippy lint); it was committed by mistake after a failing `./check.sh` |
| `7ba6c95` | Fixes that lint; gate passes |
| `5f6cc0f`, `47c5dcd` | Docs; run record |
| `afae932` | The SIGTERM smoke test waits for the socket to become 0600 instead of racing the chmod (it failed 1 run in 4 ●) |
| `a371096`, `a39b360` | Docs; run record |

The November 24 pass added three public APIs: `wdbx::replica::ReplicaConfig::load`, `wdbx::Db::last_checkpoint_error`, and `wdbx::checkpoint::load_latest_checkpoint_where`. It made no dependency or `Cargo.lock` change. At that point ABI had reported its gate green against WDBX `ed9a6a3` ◆.

## What's left, in order

1. **All seven review defects are fixed** by `claude rsi/0fd756eb` on 2026-11-24: `e5f787a`, `7914f29`, `ea7309e`, `1d090eb` (sample_k cap 4096, InvalidArgument over it), `1ce536b` (per-writer unique `.tmp` names), `2d9dd0c` (revoked key ends its open `StreamWal` with UNAUTHENTICATED), `58f48d4` (server now sends `table_capacity:<table>:<cap>`; the client maps only that to `TableCapacityExceeded`, other `ResourceExhausted` becomes an I/O error). Each has a fail-first test; `./check.sh` rc=0 on the tree. Note: a client built against the old server format will see capacity errors as I/O errors until upgraded.
2. **Re-gate consumers when source changes.** The release test run at `be7db20` closes the three ignored cases for this source. ABI and Abbey owners rerun their respective gates against any changed WDBX source selected for release. The combined T3-25 interface check remains open.
3. **Known gate weaknesses** (no action taken):
   - Two tests assert wall-clock bounds (`durability::sequential_encrypted_put_scales` < 60 s, `integration::sequential_single_put_scales_without_quadratic_stall` < 10 s). They fail only when the machine is overloaded (load average 76–333 ●); alone the integration one takes 3.3–3.7 s ●.
   - Closed 2026-11-25: the `Db::open` regression test observes the selected checkpoint sequence and verifies WAL suffix replay.
4. **Left on purpose, low value:**
   - Rewinds append before an in-memory step that can fail (needs fault injection to show).
   - No hint when a search names an unknown collection or embedder.
   - A collection rewind on an unknown collection is a no-op that still appends a record.
   - The benchmark report's commit and CPU fields are empty outside a git checkout or off macOS.
5. **Cross-repo E2E harness.** The November 24 handoff recorded five WDBX failures involving incomplete `BlockDraft`s or unauthenticated TCP `Health`. The November 25 Tier 1 and Tier 2 runs supersede those results. In the latest live T3-25 run, independent WDBX Health and Abbey status both passed. The case failed at the missing aggregate `abbey doctor` command. [T3-25 live receipt](../../scratch/crossrepo-t3-live-fixed-s6v9q6z8/result.json)

## Resume commands

Check for other writers first (the house rule), then:

```bash
cd ~/sources/repos/wdbx
```

```bash
git status --short && git log --oneline -1
```

```bash
python3 ~/.agents/skills/full-send/scripts/fullsend.py preflight --repo . --me "<your tag>"
```

```bash
CARGO_BUILD_JOBS=1 ./check.sh
```

```bash
CARGO_BUILD_JOBS=1 cargo test --workspace --release --locked -- --ignored
```

```bash
python3 ~/.agents/skills/full-send/scripts/fullsend.py mode --repo .
```

`mode` should answer `IMPROVE` (every check passing live). To work the list above, rerun `/full-send` in this repo; it picks up `.full-send/ledger.json`. One test or crate at a time:

```bash
cargo test -p wdbx-cli --locked --test cli
```

```bash
cargo test -p wdbx-client --locked --test uds_roundtrip
```

`target/` is a 5.1 GiB build cache ●; a cold `./check.sh` takes about 8 minutes with one build job ●. Gate only on a quiet machine, or the wall-clock tests above may fail.

## Open questions for Donald

**Flagged 2026-11-24, not acted on (Donald's "SPEC.md conflicts" request).** The request describes a workspace that does not match this repository, and part of it conflicts with an earlier decision, so per its own instruction nothing was changed:

- *Rust 1.85 vs 1.88:* there is no `docs/SPEC.md` (docs are `STATUS.md`, `SPEC-COVERAGE.md`, `BENCHMARKS.md`, `plans/`). The workspace pins `rust-version = "1.100"` (`Cargo.toml`) and `channel = "1.100.0"` (`rust-toolchain.toml`) ●. Nothing pins 1.85, and there is no SIMD fallback path: no `std::arch`/`core::arch`, SIMD or intrinsics code in `crates/` ●. So no feature forces 1.88 and there is nothing to raise or rewrite.
- *Unsafe ban vs FFI:* there is no FFI crate. The five crates are `wdbx`, `wdbx-proto`, `wdbx-server`, `wdbx-client` and `wdbx-cli`, and none of them contains `unsafe`, `extern "C"` or `#[no_mangle]` ●. `[workspace.lints.rust] unsafe_code = "forbid"` is an earlier decision. It is item W1.6 of the plan Donald approved (`docs/plans/2026-11-23-wdbx-completion.md`, `edaff99`), landed in `4232d95`, and `ae8c170` went through `rustix` specifically to keep it. Relaxing it to `deny`, or adding an FFI crate, would reverse that decision and add architecture.
- I checked the other repositories under `~/sources/repos` read-only: none has a `docs/SPEC.md`, a `*ffi*` crate or a 1.85/1.88 pin ●. The request may be meant for a repository that is not on this machine.

Question: which repository and SPEC.md did you mean? If you do want an FFI crate in wdbx, confirm that the W1.6 `forbid` should become `deny` with an exemption for that crate only, and say what the crate should expose.


1. **`target/` (5.1 GiB).** May it be deleted? Nothing in it is needed; the next build starts cold.
2. **`task/wdbx-finish` branch.** The branch points at `8ac1e9e`. May it be deleted?
3. **Canonical draft contract.** The November 24 handoff asked about defaulting `created_at_utc_ms` and `monotonic_time_range` to accommodate short harness drafts. The passing November 25 runs use the existing draft and authentication contracts.
4. **Merge to `main`.** It was done locally under "/full-send DO EVERYTHING". If you wanted it kept separate, `git branch -f main ae8c170` (run while on another branch) restores the old `main` with nothing lost.
5. **Remote.** There is no remote. Creating one (private) and pushing needs your go.
6. **Architecture items.** TLS, failover/consensus and shipping sealed-text keys to replicas are not built (`docs/SPEC-COVERAGE.md`). Each needs your decision before anyone starts.
