# WDBX coverage map

What is implemented, where, and which test exercises it. The CSAPS/WDBX Rev 2.0 specification text is not in this repository; this map is organised by the requirements stated in `AGENTS.md` and `README.md`, and lists what is **not** implemented. Updated at the W6 commit of `docs/plans/2026-11-23-wdbx-completion.md`. The command-line and request-size rows were added on `task/wdbx-finish` (2026-11-24).

## Durable records and provenance

| Requirement | Code | Evidence |
|---|---|---|
| Canonical CBOR `cbor-profile-v1` (sorted keys, sorted parents, -0.0 → +0.0, no NaN/Inf) | `crates/wdbx/src/cbor.rs` | `cbor` unit tests; `tests/props.rs` roundtrip, insertion-order and non-finite properties |
| SHA-256 commitment + Ed25519 signature per block | `schema.rs` (`compute_commitment`, `verify_digest`), `crypto.rs` | `tests/integration.rs::invalid_signature_in_db_is_caught_by_verify_and_rejected_by_retrieve` |
| Key rotation/revocation, full key history in the WAL | `crypto.rs` `KeyRegistry`, `mvcc.rs` `rotate_key`/`revoke_key` | `tests/integration.rs::verify_catches_compromised_or_revoked_…`; `wdbx-client/tests/replica.rs` (identical verify on replicas) |
| Integrity ≠ truth (R8): invalid blocks rejected deterministically, contradicted ones stay inspectable | `retrieval.rs` | `tests/props.rs::blocks_from_untrusted_keys_never_surface_in_retrieval`; retrieval unit tests |
| PROV-DM lineage edges | `schema.rs` `ProvEdgeKind`, `mvcc.rs::add_edge` | `tests/integration.rs::causal_backtrace_reranking_…` |

## WAL, snapshots, recovery

| Requirement | Code | Evidence |
|---|---|---|
| Single writer per store | `fsutil.rs::DirLock`, `Db::open` | `tests/durability.rs::second_open_of_same_dir_is_refused_while_first_is_alive` |
| Hash-chained, CRC-checked segmented WAL; torn-tail recovery | `wal.rs` | `tests/props.rs::torn_tail_recovers_to_a_verified_prefix`; ignored `power_loss_sweep_every_byte_of_the_tail` |
| Reopen reproduces state; `at(seq)` equals the live state at seq | `mvcc.rs` | `tests/props.rs::reopen_reproduces_the_exact_state`, `historical_snapshots_match_what_was_live_at_that_seq` |
| Append-only rewinds (global, collection) | `mvcc.rs::rewind_to`, `rewind_collection` | `tests/integration.rs::collection_scoped_rewind_preserves_audit_collection`; props |
| Atomic batch validation (invalid input leaves WAL and snapshot unchanged) | `mvcc.rs` | `tests/integration.rs::failed_put_block_and_batch_validation_leave_wal_and_snapshot_atomic`; `tests/durability.rs::mixed_dimension_batch_is_rejected_…` |
| Durable metadata (atomic + fsynced keys, blobs, DEKs) | `fsutil.rs` | `tests/durability.rs` permissions and reopen tests |

An I/O error during a WAL append or segment roll can leave a durable prefix.
The open writer then refuses further WAL writes until reopen verifies and recovers the prefix.

## Retention and erasure

| Requirement | Code | Evidence |
|---|---|---|
| Sealed `Encrypted` text, keys persisted across restarts | `dek.rs`, `mvcc.rs` | `tests/durability.rs::encrypted_block_decrypts_after_reopen`, `sealing_keys_are_durable_even_without_wal_fsync` |
| Crypto-erasure: key destroyed before tombstone; crash-safe; idempotent | `mvcc.rs::crypto_erase`, `reconcile_deks` | `tests/durability.rs` erase, interrupted-erase, torn-erase-retry, rewind tests |
| A failed checkpoint never fails the write that triggered it (`Db::last_checkpoint_error`) | `mvcc.rs::maybe_checkpoint_locked` | `tests/durability.rs::failed_checkpoint_does_not_fail_a_committed_write` |
| Blob GC | `mvcc.rs::gc_blobs`, `blobs.rs` | `tests/durability.rs::blob_gc_…`, `reuploading_an_old_blob_…` |

## Indexes and retrieval

| Requirement | Code | Evidence |
|---|---|---|
| Rebuildable indexes verified against source commitments | `shard.rs::index_root_hash`, `Db::verify` | integration and props suites |
| Exact sharded search equals brute force | `search.rs`, `index.rs` | `tests/integration.rs::search_matches_brute_force_oracle_cosine_and_l2` |
| Approximate search (HNSW) as a materialized view | `hnsw.rs`, `approx.rs` | `hnsw` unit tests (recall ≥ 0.95, deterministic graph); `tests/props.rs` approx-vs-exact and delete/rewind visibility; `docs/BENCHMARKS.md` |
| 8-term evidence-weighted retrieval | `retrieval.rs` | retrieval unit tests; `poison_bench.rs` (CSAPS §8.8) |
| Anomaly detection, write gate, pattern tables | `anomaly.rs`, `write_gate.rs`, `pattern.rs` | integration tests |

## Transport and operations

| Requirement | Code | Evidence |
|---|---|---|
| gRPC is transport only; durable bytes stay canonical CBOR | `wdbx-proto`, `wdbx-server` | RPCs carry CBOR payloads; replicas store byte-identical WAL frames (`replica.rs` tests) |
| Unix socket owner-uid admission; loopback TCP with per-request tokens | `wdbx-server/src/lib.rs`, `ops.rs`, `wdbx/src/auth.rs` | `wdbx-client/tests/auth.rs`; `auth` unit tests |
| Batch requests larger than 4 MiB (limit 256 MiB, `replica::MAX_MESSAGE_BYTES`) | `wdbx-server/src/lib.rs::memory_service` | `wdbx-client/tests/uds_roundtrip.rs::batch_request_over_four_mebibytes_is_accepted_over_uds` |
| Command line on a local store: write, search, verify, rewind | `wdbx-cli/src/main.rs` | `wdbx-cli/tests/cli.rs`; `wdbx-cli/tests/readme_quickstart.rs` runs the README quickstart as written |
| Read commands refuse a directory with no store (never create one); errors print as messages | `wdbx-cli/src/main.rs::open_existing_store`, `run` | `wdbx-cli/tests/cli.rs` |
| `wdbxd` binary: owner-only socket, SIGTERM exit 0, TCP refuses without authorized keys | `wdbx-server/src/main.rs`, `lib.rs` | `wdbx-server/tests/wdbxd.rs` |
| Read commands on a stopped replica's directory; writes refused | `wdbx-cli/src/main.rs::open_store`, `replica.rs::ReplicaConfig::load` | `wdbx-cli/tests/cli.rs` replica tests |
| Client allowlist edits are serialised (`token authorize`/`revoke` lock `<allowlist>.lock`) | `wdbx-cli/src/main.rs::lock_allowlist` | `wdbx-cli/tests/cli.rs::concurrent_token_authorizations_all_land_in_the_allowlist` |
| Metrics, health, graceful checkpoint | `wdbx-server/src/ops.rs`, `main.rs` | `tests/auth.rs`; manual SIGTERM run (W4 commit message) |
| Single-leader read replica | `wdbx/src/replica.rs`, `Db::apply_replicated`, `wdbx_client::run_replica` | `wdbx-client/tests/replica.rs` |

## Not implemented

- **Failover, leader election or consensus.** Replication is single-leader; a replica never promotes itself.
- **TLS.** TCP is loopback-only for that reason; streaming and RPCs are plaintext on loopback.
- **Shipping DEKs or blobs to replicas.** Replicas cannot decrypt sealed text or serve observation blobs.
- **Physical scrubbing on erase.** Unlinking a DEK does not erase flash/APFS blocks; KEK epoch rotation (re-wrap live keys, destroy the old KEK) would close this and is not built.
- **Sealing beyond `text`.** Embeddings, meta and state summaries of `Encrypted` blocks are plaintext in the WAL and checkpoints.
- **Persistent replay cache.** Token nonces are remembered in memory; a restart inside a token's ≤ 5-minute window could accept a captured token once.
- **Parallel HNSW build.** A 100k × 384 graph builds single-threaded (see `docs/BENCHMARKS.md`).
- **Lenient drafts over RPC.** `PutBlock`/`PutBlocksBatch` take a complete canonical-CBOR `BlockDraft`; a draft missing a field such as `created_at_utc_ms` or `monotonic_time_range` is rejected. `wdbx put-batch` accepts the short JSON form and fills the rest.
- **Evidence-weighted retrieval from the CLI.** `wdbx search` is exact cosine nearest-neighbour only; `retrieve` (the 8-term rerank), L2 and HNSW are reachable through the library and `wdbxd`.
- **Offline commands against a live store.** `wdbx` CLI commands open the store and get `Locked` while `wdbxd` runs; there is no read-only shared open.
