# full-send ledger

Goal: DO EVERYTHING AND SHOW ALL (full-send on wdbx; earlier brief in this session: Finish wdbx. Continue from any existing branch and docs/STATUS.md. 1. Work out what it is and summarize it at the top of STATUS.md. 2. Get it building and tested, with a README quickstart that works. 3. Rules: own task/ branch, failing test first, full build/fmt/lint (-D warnings)/test gate before each commit, small commits, no push/force/reset/delete, tag numbers measured vs from a log. 4. Keep STATUS.md current with questions for Donald. 5. Use superpowers and Rust skills. 6. Stop and ask before architecture changes or secrets.)

Created 2026-11-24T08:24:22+00:00 · updated 2026-11-24T16:44:16+00:00

## Requirements

| ID | Status | Requirement | Check | Last result |
|---|---|---|---|---|
| R1 | done | docs/STATUS.md opens with a summary of what WDBX is, tags numbers (measured vs from a log), and keeps 'Next steps' and 'Blocked on Donald' sections | `grep -q '^## What WDBX is' docs/STATUS.md && grep -q '^## Next steps' docs/STATUS.md && grep -q '^## Blocked on Donald' docs/STATUS.md && grep -q '●' docs/STATUS.md && grep -q '◆' docs/STATUS.md && test "$(grep -n '^## ' docs/STATUS.md \| head -1 \| cut -d: -f2-)" = '## What WDBX is'` | exit 0 at 2026-11-24T15:08:01+00:00 |
| R2 | done | README quickstart runs as written against the built binary | `cargo test -p wdbx-cli --locked --test readme_quickstart` | exit 0 at 2026-11-24T15:08:01+00:00 |
| R3 | done | wdbx search: nearest blocks with text, sealed text withheld, bad --vector rejected | `cargo test -p wdbx-cli --locked --test cli search_` | exit 0 at 2026-11-24T15:08:03+00:00 |
| R4 | done | wdbxd accepts PutBlocksBatch requests over 4 MiB (e2e finding T2-F01-01) | `cargo test -p wdbx-client --locked --test uds_roundtrip batch_request_over_four_mebibytes` | exit 0 at 2026-11-24T15:08:04+00:00 |
| R5 | done | README command 'wdbx token keygen --out client.key' writes an owner-only key | `cargo test -p wdbx-cli --locked --test cli token_keygen` | exit 0 at 2026-11-24T15:08:07+00:00 |
| R6 | done | CLI read commands work on a stopped replica's directory; writes are refused with a leader message | `cargo test -p wdbx-cli --locked --test cli replica` | exit 0 at 2026-11-24T15:08:08+00:00 |
| R7 | done | Long ignored tests pass in release (power-loss sweep, 10k x 384 HNSW recall, encrypted batch timing) | `cargo test --workspace --release --locked -- --ignored` | exit 0 at 2026-11-24T15:08:08+00:00 |
| R8 | done | docs/BENCHMARKS.md is generated output naming a commit and the run conditions | `grep -q 'Git Commit:\*\* `[0-9a-f]\{7\}`' docs/BENCHMARKS.md && grep -q 'Run conditions' docs/BENCHMARKS.md && grep -q 'Invalid blocks accepted: 0' docs/BENCHMARKS.md` | exit 0 at 2026-11-24T15:09:19+00:00 |
| R9 | done | Full gate ./check.sh passes (fmt --check, clippy -D warnings, all tests, release build) | `CARGO_BUILD_JOBS=1 ./check.sh` | exit 0 at 2026-11-24T15:09:19+00:00 |
| R10 | done | Read commands (stats, verify, dump, at, search, gc, rewind) on a missing store exit 1 with 'no WDBX store' and create nothing | `cargo test -p wdbx-cli --locked --test cli read_commands_on_a_missing_store` | exit 0 at 2026-11-24T15:10:29+00:00 |
| R11 | done | wdbx search rejects non-finite query values | `cargo test -p wdbx-cli --locked --test cli search_rejects_a_vector_with_a_non_finite` | exit 0 at 2026-11-24T15:10:29+00:00 |
| R12 | done | CLI errors print as 'error: <message>' with exit 1, not Debug structs | `cargo test -p wdbx-cli --locked --test cli errors_are_printed_as_messages` | exit 0 at 2026-11-24T15:10:29+00:00 |
| R13 | done | Every wdbx and wdbx token subcommand has a --help description | `cargo test -p wdbx-cli --locked --test cli every_subcommand_has_a_description` | exit 0 at 2026-11-24T15:10:29+00:00 |
| R14 | done | wdbxd binary: owner-only socket, clean SIGTERM exit, TCP refuses to start without authorized keys | `cargo test -p wdbx-server --locked --test wdbxd` | exit 0 at 2026-11-24T15:10:29+00:00 |
| R15 | done | BENCHMARKS.md run time is not later than its commit | `grep -q 'between about 03:15 and 03:21 EST' docs/BENCHMARKS.md && test "$(git log -1 --format=%ad --date=format:%H%M 7a94e06)" -ge 0321` | exit 0 at 2026-11-24T15:10:32+00:00 |
| R16 | done | verify --from and --to must be given together (no silent whole-log verify) | `cargo test -p wdbx-cli --locked --test cli verify_range_needs_both_ends` | exit 0 at 2026-11-24T15:10:32+00:00 |
| R17 | done | verify refuses a range that is empty, inverted or past the head | `cargo test -p wdbx-cli --locked --test cli verify_rejects_a_range_that_checks_nothing` | exit 0 at 2026-11-24T15:10:32+00:00 |
| R18 | done | A directory with only an empty wal/ is not treated as a store (no key material written by a read) | `cargo test -p wdbx-cli --locked --test cli a_directory_with_only_an_empty_wal` | exit 0 at 2026-11-24T15:10:32+00:00 |
| R19 | done | Every read command (stats, verify, dump, at, search) works on a replica directory | `cargo test -p wdbx-cli --locked --test cli every_read_command_works_on_a_replica` | exit 0 at 2026-11-24T15:10:32+00:00 |
| R20 | done | The sequential-put scaling test catches a per-write cost that grows with block count (code-review finding on I19: the 5x+0.5s rule passed a 9x slowdown on a fast machine); early/late chunk minima, late < 3x early + 20ms | `CARGO_BUILD_JOBS=1 cargo test -q -p wdbx --test integration sequential_single_put_scales` | exit 0 at 2026-11-24T16:44:02+00:00 |

## Assumptions

- **A1** Work stays on branch task/wdbx-finish in the single checkout, not on main — why: Donald's brief for this task says 'Work on your own task/ branch', which overrides the global main-only policy for this task. Reverse: git -C ~/sources/repos/wdbx switch main (the branch keeps every commit)
- **A2** 'DO EVERYTHING' covers integrating the finished branch into local main by fast-forward only, after the audit and a green gate, announced in LOG first; never pushed — why: Global policy: integrate completed, reviewed, tested work into local main when conflict-free and authorized; the merge was the open question and this prompt says do everything; main has not moved, so it is a pure fast-forward. Reverse: git -C ~/sources/repos/wdbx branch -f main ae8c170 (while not checked out on main) restores the old main; no commit is lost
- **A3** wdbx/target (3 GiB) is not deleted — why: Full-send hard stop: no deleting caches to make room; Donald has not answered that question. Reverse: n/a; Donald can delete it any time, the next gate builds cold
- **A4** The five remaining wdbx e2e failures are fixed in the harness, not in WDBX — why: They send BlockDrafts without required fields (created_at_utc_ms, monotonic_time_range) or expect TCP Health without a token, which W4 forbids by design; the harness lives in ~/sources/repos/.work/e2e-suite, owned by antigravity abbey-v1/e94eb9e3, outside this repo; making BlockDraft lenient is a wire/API contract change. Reverse: Add #[serde(default)] to those BlockDraft fields if Donald wants lenient drafts (additive, but changes the canonical draft contract)
- **A5** Two wall-clock tests (sequential_* scales) keep their bounds — why: They pass alone in 3.5 s of a 10 s bound and in every gate below load ~150; failures were only at load 76-333 on docs-only diffs; loosening them would weaken the regression they guard. Reverse: Raise the bounds or mark them #[ignore] if gates must run on an overloaded machine
- **A6** Harness-level bypasses and new architecture (TLS, failover, sealed-key shipping to replicas) are out of scope — why: The brief says stop and ask before architecture changes; none is needed for the requested outcome. Reverse: n/a

## Improvements

- **I1** [done] A failed checkpoint after a committed write no longer reports the write as failed (retry would duplicate it); the failure is exposed via Db::last_checkpoint_error (`cargo test -p wdbx --locked --test durability failed_checkpoint_does_not_fail`)
- **I2** [done] Blob GC collects crash-leftover *.tmp files older than min_age (`cargo test -p wdbx --locked --test durability blob_gc_collects_old_temp_files`)
- **I3** [done] wdbx dump lists the whole log by default (was the first 100 records) and rejects an inverted or past-head range (`cargo test -p wdbx-cli --locked --test cli dump_lists_the_whole_log`)
- **I4** [done] wdbx replication-key on a missing store fails instead of creating a store and minting a key (`cargo test -p wdbx-cli --locked --test cli replication_key_on_a_missing_store`)
- **I5** [done] Concurrent wdbx token authorize/revoke calls no longer race on authorized_keys.cbor (lost updates on the security allowlist, spurious File exists errors) (`cargo test -p wdbx-cli --locked --test cli concurrent_token_authorizations`)
- **I6** [done] Rotating after revoking the active key keeps the old key revoked (rotate overwrote Revoked with Rotated, making revoked-key blocks valid again) (`cargo test -p wdbx --locked --test key_registry rotating_after_revoking`)
- **I7** [done] A second revocation never clears 'compromised' or moves revoked_at later (`cargo test -p wdbx --locked --test key_registry a_second_revocation_never_clears`)
- **I8** [done] Open ignores a checkpoint whose wal_head_hash does not match this store's WAL record at its seq (foreign or stale checkpoints were loaded as the store's state) (`cargo test -p wdbx --locked --test durability checkpoint_from_a_different_history`)
- **I9** [done] Approximate search returns k live hits after the nearest blocks are deleted (returned 0 of 1 with 18 live blocks) (`cargo test -p wdbx --locked --test props approximate_search_still_returns_k_hits`)
- **I10** [rejected] placeholder (`false`)
- **I11** [done] wdbxd shuts down on SIGTERM/Ctrl-C while a replica's WAL stream is open (graceful shutdown waited forever) (`cargo test -p wdbx-client --locked --test uds_roundtrip shutdown_finishes_while_a_replica_stream_is_open`)
- **I12** [done] KeyRegistry::load_or_create refuses a group/world-readable keys.cbor (holds the node signing secret) (`cargo test -p wdbx --locked --test key_registry a_group_or_world`)
- **I13** [done] Verify RPC rejects an empty, inverted or past-head range like the CLI does (`cargo test -p wdbx-client --locked --test uds_roundtrip verify_rpc_rejects`)
- **I14** [done] wdbxd --leader-pubkey without --replica-of refuses to start instead of running as a writable leader (`cargo test -p wdbx-server --locked --test wdbxd leader_pubkey_without`)
- **I15** [done] Revoking a client key ends its open StreamWal (`cargo test -p wdbx-client --test auth --locked revoking_a_key_ends_its_open_wal_stream`)
- **I16** [done] wdbx-client maps only real table-capacity ResourceExhausted to TableCapacityExceeded (`cargo test -p wdbx-client --lib --locked only_table_capacity_maps`)
- **I17** [done] CheckAnomaly sample_k is capped (InvalidArgument over the cap) (`cargo test -p wdbx --lib --locked an_oversized_sample_k_is_refused`)
- **I18** [done] Concurrent identical put_blob uses unique temp names (`cargo test -p wdbx --lib --locked concurrent_identical_durable_writes_do_not_collide`)
- **I19** [done] Make the sequential-put scaling test load-insensitive (first vs last 2k chunk ratio, not a 10s wall clock); baseline gate failed on it at load avg 315 (14.6s) (`cargo test -p wdbx --test integration --locked sequential_single_put_scales`)

## Runs

- 2026-11-24T08:46:00+00:00 · finish · claude-code · wdbx finished on task/wdbx-finish: STATUS summary, tested README quickstart, wdbx search, wdbxd 256 MiB requests, bare-file key writes, CLI on replica dirs, benchmarks regenerated quiet; three audit rounds folded in (missing-store guard, finite vectors, readable errors, help text, wdbxd binary test, verify ranges). Gate 102 passed. main fast-forwarded locally per A2; not pushed. (f18972e, 56b0907, 2ebcff5, 88ce3a6, ebb49e1, 9b3163a, 7a94e06, 67e2e08, 5b387d0, d6937eb, 58666bd, 441f09f)
- 2026-11-24T09:40:32+00:00 · improve · claude-code · Improve pass: I1 checkpoint failure no longer fails a committed write (Db::last_checkpoint_error), I2 blob GC collects stale *.tmp, I3 dump lists whole log and rejects bad ranges, I4 replication-key refuses a missing store. Candidates from a fresh bug review; 4 kept, 0 rejected; stopped as the rest were low value or not deterministically testable. Gate 106 passed. main fast-forwarded. (690b060, bf93ef9, 2128210)
- 2026-11-24T11:45:53+00:00 · improve · claude-code · Finish all: checkout back on main; I5 serialises token authorize/revoke on the allowlist (16 concurrent authorizations failed 3/3 before). Gate 107 passed; verify ok for R1-R19 and I1-I5. (1098b42)
- 2026-11-24T13:00:48+00:00 · improve · claude-code · complete all with a workflow: 7 read-only finders + 2 refuting skeptics each (39 agents) confirmed 12 of 16 findings; fixed the top 5 by value/risk: I6/I7 one-way key revocation, I8 checkpoint bound to the WAL, I9 approx search after deletes, I11 wdbxd shutdown with an open replica stream. I10 is a mistaken placeholder (rejected). 545dac3 was committed with a failing clippy gate, fixed in 7ba6c95. Remaining 7 findings listed in STATUS next steps. Gate 113 passed. (5f7a045, 352fac5, 17ea88e, 545dac3, 7ba6c95, 5f6cc0f)
- 2026-11-24T13:18:12+00:00 · improve · claude-code · Follow-up in the same pass: fixed my own racy wdbxd smoke test (afae932) after a full-send verify failed once on R9; two verifies then passed. (afae932, a371096)
- 2026-11-24T14:04:43+00:00 · improve · claude-code · I12 keys.cbor refused when group/world readable, I13 Verify RPC validates range, I14 wdbxd --leader-pubkey requires --replica-of; 3 kept, 0 rejected; gate 116 passed (e5f787a,7914f29,ea7309e)
- 2026-11-24T15:07:43+00:00 · improve · claude-code · Fixed 4 defects test-first: stream revocation, ResourceExhausted mapping, sample_k cap, put_blob tmp race; gate rc=0 (1d090eb,1ce536b,2d9dd0c,58f48d4)
- 2026-11-24T16:33:38+00:00 · improve · claude-code · I19: load-insensitive scaling test; baseline gate failed on wall-clock flake under load (4d51ea4)
