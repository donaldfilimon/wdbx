# WDBX handoff

Written 2026-11-24 by `claude wdbx/e53d1fda` for the next owner. `docs/STATUS.md` has the longer story; this file is what you need to pick the work up.

Numbers are tagged: ● measured by this session on this machine at the commit named; ◆ copied from a log, commit message or generated document.

## State in one paragraph

WDBX builds, its full gate passes, and the README quickstart runs as written. All work is on local `main` (the checkout is on `main`; `task/wdbx-finish` points at the same commit). Nothing is pushed and the repository has no remote. The tree is clean. Every requirement in the full-send ledger (`.full-send/LEDGER.md`, R1–R19) is done and every improvement there is done except I10, a placeholder registered by mistake and marked rejected.

## What's done

Starting point: `main` at `ae8c170` (W1–W6 of `docs/plans/2026-11-23-wdbx-completion.md`, by the previous owner). This handoff covers the 30 commits `ae8c170..a39b360` plus the commit that adds this file.

### Measured results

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

Public API changes are additive only: `wdbx::replica::ReplicaConfig::load`, `wdbx::Db::last_checkpoint_error`, `wdbx::checkpoint::load_latest_checkpoint_where`. No dependency or `Cargo.lock` change. `../abi` reported its gate green against wdbx `main` at `ed9a6a3` ◆ (its LOG line); it has not re-run against `a39b360`.

## What's left, in order

1. **Four of seven defects remain** (items 1, 3 and 7 below were fixed by `claude rsi/0fd756eb` at `e5f787a`, `7914f29`, `ea7309e`; `./check.sh` rc=0, 116 passed ● on that tree; the first two gate attempts failed once on a clippy lint in my new test and once on the known wall-clock test at load 114). Original list, from a read-only workflow review (7 finders, 2 refuting skeptics per finding; each survived both). Not fixed because full send takes at most five per pass. Highest value first:
   1. `KeyRegistry::load_or_create` (`crates/wdbx/src/crypto.rs`) accepts a group/world-readable `keys.cbor`, which holds the node signing secret; every other secret file is refused when too open.
   2. Revoking a client key does not end that client's already-open `StreamWal` (`crates/wdbx-server/src/lib.rs`, token checked only when the stream starts).
   3. The `Verify` RPC does not validate its range (`crates/wdbx-server/src/lib.rs`); the CLI does since `441f09f`.
   4. `wdbx-client` maps every gRPC `ResourceExhausted` to `TableCapacityExceeded` (`crates/wdbx-client/src/lib.rs` `map_status`), mislabelling message-size errors.
   5. `CheckAnomaly`'s `sample_k` from the wire is unbounded (`crates/wdbx/src/anomaly.rs`, all-pairs cost).
   6. Concurrent `put_blob` of identical bytes can race on the shared `<digest>.tmp` name (`crates/wdbx/src/fsutil.rs` `tmp_sibling`).
   7. `wdbxd --leader-pubkey` without `--replica-of` starts as a writable leader (`crates/wdbx-server/src/main.rs`, `requires` is one-way).

   For each: write the failing test first, register it with `fullsend.py improve --expect-fail`, fix, run `./check.sh`, then commit only if it passed.
2. **Re-gate the dependents** against wdbx `a39b360`: `../abi` (`./check.sh` there) and `../abbey`. Their owners run this, not the wdbx owner.
3. **Known gate weaknesses** (no action taken):
   - Two tests assert wall-clock bounds (`durability::sequential_encrypted_put_scales` < 60 s, `integration::sequential_single_put_scales_without_quadratic_stall` < 10 s). They fail only when the machine is overloaded (load average 76–333 ●); alone the integration one takes 3.3–3.7 s ●.
   - No test observes which checkpoint `Db::open` loaded, so wrongly rejecting a good checkpoint (I8) would only make open slower.
4. **Left on purpose, low value:**
   - Rewinds append before an in-memory step that can fail (needs fault injection to show).
   - No hint when a search names an unknown collection or embedder.
   - A collection rewind on an unknown collection is a no-op that still appends a record.
   - The benchmark report's commit and CPU fields are empty outside a git checkout or off macOS.
5. **Cross-repo e2e harness** (`~/sources/repos/.work/e2e-suite`, owned by `antigravity abbey-v1/e94eb9e3`): its five remaining wdbx failures send `BlockDraft`s without required fields or expect TCP `Health` without a token. That is a harness fix, unless Donald wants lenient drafts (question 3 below).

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
2. **`task/wdbx-finish` branch.** It points at `main`. May it be deleted? Your single-`main` policy suggests yes. Deleting a branch needs your go.
3. **Lenient drafts?** Should `BlockDraft` fields such as `created_at_utc_ms` and `monotonic_time_range` get defaults, so the e2e harness's short drafts are accepted? It is an additive change, but it changes the canonical draft contract. The default answer is no: fix the harness.
4. **Merge to `main`.** It was done locally under "/full-send DO EVERYTHING". If you wanted it kept separate, `git branch -f main ae8c170` (run while on another branch) restores the old `main` with nothing lost.
5. **Remote.** There is no remote. Creating one (private) and pushing needs your go.
6. **Architecture items.** TLS, failover/consensus and shipping sealed-text keys to replicas are not built (`docs/SPEC-COVERAGE.md`). Each needs your decision before anyone starts.
