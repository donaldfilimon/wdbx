# WDBX completion plan (2026-11-23)

Owner: claude wdbx/3821780a, approved by Donald 2026-11-23. Abbey work is out of scope here (antigravity abbey-v1 and claude abbey-hub own abbey). Every phase lands as gated, path-only commits on local `main`.

Real gaps found in WDBX while reading the code (beyond the requested extras):
- Per-block encryption keys live only in `WriterState.encrypted_keys` (`crates/wdbx/src/mvcc.rs:94`), so every `Encrypted` block becomes undecryptable after `Db::open`. This is a data-loss bug.
- The single-writer WAL lock is never held. `wal.rs:66` drops the fd-lock guard right after `try_write`, so two processes can open one store and corrupt it.
- `crypto_erase` removes the key before it checks whether the block exists, and it can't erase blocks a rewind has hidden. `keys.cbor` and blob writes are never fsynced.
- Several WAL record kinds are unsigned, and the genesis key is never logged in the WAL. That blocks authenticated replication until it's fixed (see W5).
- `BlobStore::gc` (`crates/wdbx/src/blobs.rs:56`) is never called; blobs only grow.
- `proptest` is used only in `tests/integration.rs`, never in `src/`; no workspace lints (`unsafe_code` not forbidden).
- `wdbxd` has no authentication on UDS or TCP and no checkpoint on shutdown (`crates/wdbx-server/src/main.rs`).
- Abbey v1 plan lists `rewind.rs`; rewinds actually live in `mvcc.rs` (`rewind_to`, `rewind_collection`). Fine as is; noted so nobody recreates it.


## Phases

### W1 — durability and correctness fixes (ordered; each a test-first commit)
1. **Real single-writer lock.** `WalWriter::open` drops the `fd-lock` guard right after `try_write` (`wal.rs:66`), so nothing is locked. Move to a directory lock taken first in `Db::open` (before `KeyRegistry::load_or_create`), held by an owning guard type stored in `Db`. Test: a second `Db::open` on the same dir returns `WdbxError::Locked`.
2. **Durable writes.** Shared `write_atomic_0600(path, bytes)`: `create_new` + mode 0600 at creation, write, `sync_all`, rename, fsync the directory. Use it for `keys.cbor` (today it has no fsync and does `set_permissions` after the write with `let _ =`) and for blob writes, so blobs are durable before the WAL append.
3. **Persistent per-block DEKs.** New `crates/wdbx/src/dek.rs` holding a `DekStore` with one file per block, `deks/<2hex>/<64hex>.dek`, containing canonical-CBOR `WrappedDek{v, block_id, kek_id, nonce, ct}`. Keys are wrapped with ChaCha20-Poly1305 under a KEK (`kek.cbor` at mode 0600, open refused if it is group/world-readable, path overridable by `DbOptions.kek_path`) with AAD `b"wdbx-dek-v1"‖block_id`, so a wrapped key can't be swapped onto another block. Per-block files keep a put at O(1) and make an erase a single unlink. Put order is DEK, then blob, then WAL record. `DekStore` replaces `WriterState.encrypted_keys`. DEKs never go into the WAL, checkpoints or RPCs.
4. **Fix `crypto_erase`.** Today it removes the key before the NotFound check, and it only finds blocks in the current snapshot. New order: look the block up in WAL history (NotFound before touching anything); write and fsync an `.erasing` marker; destroy the DEK (always fsync); append Tombstone plus the tombstone block in one `append_batch`; remove the marker. On open, reconcile: a leftover marker means finish the erase; delete orphan DEKs that have no PutBlock anywhere in history; list encrypted blocks that have no key in `WalOpenReport.missing_deks`.
5. **Blob GC.** `Db::gc_blobs()`. The live set is every BlobRef in any WAL record, because rewinds can bring blocks back, minus sealed blobs whose DEK has been destroyed. `verify` never reads blobs, so collecting those is safe. Exposed as `wdbx gc` and through `WdbxStore`, the RPC, the server and the client.
6. **Lints.** Add `[workspace.lints.rust] unsafe_code = "forbid"` and `lints.workspace = true` in every crate.
- **Tests:**
  - Encrypted put, reopen, decrypt works. Erase, reopen, decrypt fails, and `verify` is clean.
  - Fault injection: crash after the marker, after destroy, and before the WAL append.
  - Rewind past an erase still can't decrypt. Erasing a block hidden by a rewind works. Erase is idempotent.
  - Wrong KEK or a swapped block_id fails. KEK permissions that are too open are refused.
  - A batch with mixed retention classes.
  - `sequential_encrypted_put_scales` (2k puts, `FsyncPolicy::Always`).
- **Documented limits:** only `text` is sealed; embeddings, meta and state summary stay plaintext in the WAL and in checkpoints. On APFS and SSDs an unlink does not physically remove bytes. Full erasure needs KEK epoch rotation, which is optional follow-up work, and the docs will say so.

### W1b — requested by antigravity abbey-v1 (dependents abi, abbey)
- Keep every public `wdbx` and `WdbxStore` API backward-compatible; additions only. Post each Cargo.toml or API change in LOG.
- Expose `put_blocks_batch` as a `PutBlocksBatch` RPC (proto, `wdbxd`, `wdbx-client`, a `WdbxStore` method with a default that falls back to per-block puts) and as a `wdbx put-batch` CLI command.
- Check embedding dimension for a `(collection, embedder)` across shards. Test: a batch whose second vector lands on another shard with the wrong dimension is rejected with `DimensionMismatch`, and the WAL and snapshot stay unchanged. (Findings T2-F01-01 and T2-F01-02.)

### W2 — proofs (proptest, sweeps)
- `crates/wdbx/tests/props.rs` (new) using `proptest`:
  - canonical CBOR: encode∘decode identity; byte determinism under shuffled map/parent order; `-0.0`→`+0.0`; NaN/Inf rejected; arbitrary bytes into `from_canonical_bytes` never panic.
  - WAL: random record sequences, reopen equals in-memory state; truncation at any random offset of the tail recovers to a prefix with a valid hash chain; arbitrary segment bytes never panic `verify_wal_segments`.
  - history: `db.at(s)` equals a fresh store replayed to `s` (block set + `index_root_hash`) for random s, including across `rewind_to`/`rewind_collection`.
  - retrieval: invalid-signature/revoked blocks never appear in results for random queries.
- `#[ignore]` exhaustive power-loss sweep: truncate at every byte of the last N records and reopen. Documented in CLAUDE.md as `cargo test -p wdbx --release -- --ignored`.

### W3 — approximate index
- `crates/wdbx/src/hnsw.rs`: deterministic HNSW (level from `xxh3(block_id)`, fixed M/ef_construction, ties broken by block id) per `(collection, embedder_id)` next to the existing `ExactSlabIndex` in `index.rs`. Treated as a materialized view: rebuilt on open from the snapshot, never checkpointed, never part of `index_root_hash`; deletes mark tombstones and trigger rebuild past a threshold.
- `SearchMode { Exact, Approx { ef } }` on `search_vectors` and `RetrievalQuery` (default `Exact`, so the API change is additive); proto field + server/client mapping.
- Tests: recall@10 ≥ 0.95 vs exact on a 2k×64 clustered fixture in the normal suite (10k×384 behind `#[ignore]`, run in release); same inputs → same graph hash; delete/reinsert parity. Extend `benches/search.rs` and `wdbx bench --usl` with an approx column; regenerate `docs/BENCHMARKS.md` from real runs at the commit.

### W4 — wdbxd auth + ops
- **UDS**: socket created 0600; peer-credential check (`tokio::net::UnixStream::peer_cred`) admits only the owning uid (configurable allowlist).
- **TCP** (still loopback-only): required bearer token = Ed25519 signature over `(key_id, expiry_ms, nonce)` by a key in `authorized_keys.cbor`; verified in a tonic interceptor, expiry and replay window enforced. `wdbx token issue|authorize|revoke` CLI; `wdbx-client` gains a token option.
- **Ops**: `Health` reports head_seq/wal hash/uptime; new `Metrics` RPC (request counts, latency histogram buckets, WAL bytes); on SIGINT/SIGTERM: drain, `flush`, `checkpoint_now`, exit 0.
- Tests in `uds_roundtrip.rs`/new `auth.rs`: wrong uid simulated via allowlist, missing/expired/forged/replayed tokens rejected, valid token accepted, shutdown leaves a checkpoint and reopen matches.

### W5 — single-leader read replica
Code facts that shape the design:
- The genesis key is never logged in the WAL.
- `rotate_key` logs only the new key.
- `DeleteBlock`, `Tombstone`, `EdgeUpdate`, `KeyEvent` and `Meta` records are unsigned.
- `compute_hash` leaves out `ts_ms`.

So the chain plus per-record signatures can't authenticate a stream, and the leader has to attest its head.

1. **Key history in the WAL.**
   - A new store writes a genesis `KeyEvent` at seq 1.
   - `rotate_key` also logs the old key's `Rotated` record, attested by the outgoing key.
   - Existing stores replicate through a handshake `GetKeyRegistry` RPC, accepted only if it contains the operator-pinned **full public key** (`--leader-pubkey`).
   - A key is trusted if it is pinned, or was introduced by a `KeyEvent` covered by an attestation from a key already trusted.
2. **WAL.**
   - Factor `decode_frame` out of `open` and `verify_wal_segments`.
   - Add `WalWriter::append_raw_batch(&[WalRecord])`, which checks seq continuity, `prev_hash` and the recomputed hash, writes deterministic framing (byte-identical) and always fsyncs.
   - Add `WalWriter.durable_seq`, so the leader streams only fsynced records.
3. **Proto, transport only:**
   - `GetKeyRegistry`.
   - `StreamWal{from_seq, expect_prev_hash}`, a server stream of `WalFrame{records: raw frames, att: Attestation{seq, head_hash, ts_ms, signer_key_id, sig}}`.
   - On a hash mismatch at `from_seq-1` it returns `FAILED_PRECONDITION("diverged at seq N")`.
   - The leader serves `records[seq-1]` (no linear scan) and tails new records with a std Condvar, `Db::wait_for_head`, called via `spawn_blocking` because the core crate has no tokio.
4. **Replica `Db`.**
   - `DbOptions.role = Replica{pin}`.
   - `KeyRegistry::verify_only`: no signer, and it never mints keys.
   - Registry and pin live in `replica.cbor`, never in the WAL.
   - Every mutator returns `WdbxError::ReadOnly`.
   - `apply_replicated(frame)` hard-rejects, reporting the exact seq, in this order: CRC, then seq continuity, then the hash chain, then the attestation, then per-record checks. The per-record checks are digest, signature, `blk.seq == rec.seq`, and signatures on reverts and patterns; they are factored out of `verify()` into `verify_record`.
   - Key-status changes are reported as issues, as `verify()` does, not rejected.
   - Then `append_raw_batch`, then `apply_wal_record_to_snapshot`, then publish the snapshot.
   - Restart resumes from `head+1` and `head_hash`.
5. `wdbxd --replica-of <socket|addr> --leader-pubkey <hex>`.

**Tests:**
- Segments are byte-identical after catch-up.
- Each of these is rejected at its exact seq: a flipped payload byte, a flipped header timestamp, a reordered or skipped seq, a forged unsigned KeyEvent, and an attestation from an unpinned key.
- A wrong pin fails the handshake.
- Kill the replica mid-batch, then resume.
- A diverged leader returns FAILED_PRECONDITION.
- A rotation is followed across it.
- Rewinds give an identical `index_root_hash`.
- Writes on the replica return ReadOnly; replica `verify` is clean; the replica can't decrypt.

**Scope:** no failover or consensus. DEKs and blobs are not shipped; a `FetchBlob` RPC is optional. Streaming stays on UDS and loopback, because TCP has no TLS (that is follow-up work, stated in the docs).

### W6 — docs and evidence
- README feature list, `CLAUDE.md` (commands for new CLI, ignored sweep, architecture deltas), `docs/BENCHMARKS.md` regenerated at the final commit with host + commit, and `docs/SPEC-COVERAGE.md` mapping CSAPS/WDBX Rev 2.0 sections to code/tests and listing what is not implemented.


## Verification
- Per phase: `./check.sh` exit 0 on the exact committed tree; named new tests listed in the `done` line.
- W2: `cargo test -p wdbx --release -- --ignored` exit 0 (power-loss sweep).
- W3: recall test output and regenerated BENCHMARKS table from a real `wdbx bench --usl` run.
- W4/W5 end-to-end by hand in a temp dir: start `wdbxd` leader on a temp socket, `wdbx token issue`, run a client write; start `wdbxd --replica-of`; `wdbx verify` and `wdbx stats` on both show identical head hash; SIGTERM leader → checkpoint present → reopen clean.

## Status (2026-11-23)

| Phase | Commit | Notes |
|---|---|---|
| Plan | `edaff99` | |
| W1 + W1b | `4232d95` | Lock, durable metadata, persisted DEKs, crash-safe erase, blob GC, PutBlocksBatch/GcBlobs, lints. Review fixes: GC grace refresh on re-upload, torn-erase retry, DEKs always durable. |
| W2 | `94b48a9` | Property suite + ignored power-loss sweep; mutation of `Db::at` caught. |
| W3 | `e30d3bb` | HNSW + cache. Review fixes: ef clamp, per-key locks, LRU cap. Bench queries fixed to be in-distribution. |
| W4 | `25c4f6e` | Token auth, uid filter, metrics, clean shutdown. Security-review fixes: metrics cardinality, bounded replay cache, checked claim arithmetic, poison-tolerant locks, key-id binding. |
| W5 | `e600c83` | Attested replication. Deviations from this plan: a leader replication identity attests frame bytes (instead of per-record signature checks and a genesis KeyEvent); replicas do not re-judge block signatures. Review fixes: key events advance the head, byte-capped batches, apply-before-persist with rollback, non-regressing registry merge, `rotate_key` logs the outgoing key's record. |
| W6 | this commit | README, CLAUDE.md, `docs/SPEC-COVERAGE.md`, `docs/BENCHMARKS.md` regenerated at `e600c83`. |

Open items are listed under "Not implemented" in `docs/SPEC-COVERAGE.md`.
