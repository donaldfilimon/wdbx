# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`AGENTS.md` is the canonical repo guide (toolchain, gate, engineering invariants, git discipline); read it first. This file adds commands and architecture context. Current status, next steps and anything blocked on Donald: `docs/STATUS.md`.

## Commands

Toolchain is pinned to Rust `1.100.0` (edition 2024) via `rust-toolchain.toml`. `wdbx-proto` compiles `proto/wdbx.proto` at build time, so `protoc` must be on `PATH`.

```sh
./check.sh                                   # the required gate: fmt --check, clippy -D warnings, tests, release build
cargo test -p wdbx --locked                  # one crate
cargo test -p wdbx --test integration --locked torn_tail   # one integration test by name filter
cargo test -p wdbx --lib retrieval:: --locked              # unit tests in one module
cargo test -p wdbx-client --test uds_roundtrip --locked    # server/client gRPC round trip over a Unix socket
cargo test -p wdbx-cli --locked                            # `wdbx` binary tests, including the README quickstart
cargo bench -p wdbx --bench search           # criterion benchmark
cargo test -p wdbx-client --test auth --locked     # wdbxd token auth / uid filtering end to end
cargo test -p wdbx-client --test replica --locked  # leader -> replica streaming end to end
cargo test --workspace --release --locked -- --ignored   # power-loss sweep, 10k x 384 HNSW recall
cargo run -p wdbx-cli -- --help              # `wdbx` CLI: verify, stats, dump, rewind, at, put-batch, search, gc, token, replication-key, poison-bench, pattern-bench, bench
cargo run -p wdbx-server -- --help           # `wdbxd` daemon (UDS, loopback TCP via --listen, --replica-of)
```

`./target/release/wdbx bench --usl --out-doc docs/BENCHMARKS.md` regenerates the benchmark doc from a real run (it records the commit and CPU); never edit its numbers by hand. Property tests live in `crates/wdbx/tests/props.rs`; keep `props.proptest-regressions` committed.

Both binaries take `--data-dir` (env `WDBX_HOME`, default `~/Library/Application Support/wdbx`). Use a temp dir when experimenting so you never touch a real store. A store is single-writer: while `wdbxd` (or any `Db`) has it open, `wdbx` commands on it fail with `error: database locked by another writer` (`WdbxError::Locked`). macOS caps Unix socket paths near 104 bytes, so long temp dirs need a short `--socket`.

## Architecture

Workspace crates and dependency direction: `wdbx` (core library, everything real lives here) ← `wdbx-proto` (tonic/prost types, transport only) ← `wdbx-server` (`wdbxd`) and `wdbx-client`; `wdbx-cli` depends only on `wdbx` and opens the store directly. CLI commands open the store through `open_store` in `wdbx-cli/src/main.rs`, which opens a replica's directory read-only; commands that need existing data go through `open_existing_store`, which refuses a directory without `wal/` and `keys.cbor` instead of creating a store.

**API compatibility.** `../abi` and `../abbey` depend on these crates by path. Keep changes additive: add methods (trait methods with default bodies), not fields on public structs built by literal (`DbOptions`, `WalOpenReport`, `RetrievalQuery`); add proto fields, never renumber. Post API or Cargo changes in the shared coordination LOG.

**One trait, two backends.** `store::WdbxStore` is the async API. `EmbeddedStore` wraps an in-process `Arc<Db>`; `wdbx-client` implements the same trait over gRPC to `wdbxd`. Adding an operation means touching `Db`, the trait, `EmbeddedStore`, `wdbx.proto`, the server handler, and the client, and the `uds_roundtrip` test should cover it. New `Db` methods that write must call `self.writable()?` first (replicas are read-only).

**Write path (`mvcc.rs::Db`).** A single writer `Mutex<WriterState>` holds the WAL writer, key registry, the in-memory record list and per-block encryption keys. A write: builds and signs a `WDBXBlock` (canonical CBOR → SHA-256 → Ed25519, see `cbor.rs`/`crypto.rs`), clones the current `Snapshot`, applies the change, appends a `WalPayload` record to the WAL, then publishes the new snapshot through `ArcSwap`. Readers call `Db::snapshot()` and never block on the writer. `put_blocks_batch` signs in parallel with rayon once a batch reaches 64 drafts. `Encrypted` retention seals the text with ChaCha20-Poly1305 into a blob; its per-block key is persisted by `dek.rs` (one wrapped file per block under `kek.cbor`) *before* the WAL record. `put_blocks_batch` stages a batch's sealed blobs and keys in an `fsutil::DurableWrites` and commits them with one `F_FULLFSYNC` per device on Apple platforms (plain `fsync` per file and directory first, via `rustix`); single puts, erasure and the KEK stay fully synced per file. `fsutil::device_flushes_on_this_thread` lets tests count flushes. `crypto_erase` writes an intent marker, destroys the key, then logs Tombstone + tombstone block in one batch; `reconcile_deks` in `Db::open` finishes interrupted erases (`Db::recovery_report()`). The store lock (`fsutil::DirLock`, std `File::try_lock`) is held for the `Db`'s lifetime.

**Durability and recovery.** On-disk layout under the data dir: `wdbx.lock`; `wal/` (segmented, CRC32 plus a SHA-256 hash chain, torn tails truncated on open; `wal.rs`); `checkpoints/`; `blobs/` (content-addressed); `keys.cbor` (block-signing registry); `kek.cbor` + `deks/` (sealing keys, owner-only); optionally `authorized_keys.cbor` (client allowlist), `replication.key` (leader identity) and `replica.cbor` (a replica's pinned leader key). Secret files are created 0600 via `fsutil::write_atomic_private` and refused if group/world-readable. `Db::open` loads the latest checkpoint unless a `RevertGlobal` follows it, then replays the remaining WAL via `apply_wal_record_to_snapshot`. `Db::at(seq)` replays history to an earlier point without mutating anything. Rewinds append signed `RevertGlobal`/`RevertCollection` records and never truncate.

**Snapshot and shards (`shard.rs`).** A `Snapshot` holds N `Shard`s (block maps, provenance edges, a per-shard `VectorIndex`), a block→shard index, per-collection sets, and pattern tables. Placement is `xxh3(collection ++ block_id) % num_shards`. `index_root_hash` commits the indexes so `verify` can check that they match their source records.

**Reads.**
- `search.rs`/`index.rs`: exact, parallel cosine/L2 top-k across shards, keyed by `(collection, embedder_id)`.
- `hnsw.rs`/`approx.rs`: approximate search (`SearchMode::Approx { ef }` via `Db::search_vectors_with` / `retrieve_with`). Graphs are cached per `(collection, embedder, metric)` in `Db`, refreshed from the WAL delta, rebuilt on rewinds, never persisted and never part of `index_root_hash`.
- `retrieval.rs`: evidence-weighted reranking. The score is semantic similarity plus seven weighted terms (`RetrievalWeights`: regime, utility, provenance, reuse risk, staleness, version delta, constraint delta). Blocks with an invalid signature or digest or a revoked key are hard-excluded with an `ExclusionReason`. Contradicted blocks stay visible with an `EvidenceBreakdown` (integrity is not truth).
- `anomaly.rs`: k-NN L2 outlier report.
- `write_gate.rs`: the `p_write` decision behind `propose_write`.
- `pattern.rs`: separate scoped, authority-tagged pattern tables, persisted through their own WAL kinds and checkpoints.

**Server and replication.** `wdbx-server` admits Unix-socket peers by uid and requires per-request Ed25519 tokens on loopback TCP (`wdbx/src/auth.rs`, tonic interceptor in `wdbx-server/src/ops.rs`). Replication (`wdbx/src/replica.rs`): the leader attests each streamed batch with its replication identity over the exact frame bytes; `Db::apply_replicated` verifies, applies in memory, then appends byte-identical frames (`WalWriter::append_raw_batch`). Replicas do not re-judge block signatures; `verify()` reports the same issues as on the leader.

**Verification.** `Db::verify` re-walks the WAL chain and re-checks every block's digest, signature and key status, then compares the index root. `poison_bench.rs` is the CSAPS §8.8 semantic-poisoning benchmark exposed through `wdbx poison-bench`. `docs/BENCHMARKS.md` records observed numbers tied to a commit; rerun and update it rather than editing figures by hand.

## Tests

- `crates/wdbx/tests/integration.rs`: end-to-end behaviour of `Db`. It covers WAL tamper and torn-tail recovery, signature/revocation checks in `verify`, global and collection rewinds, brute-force oracle parity for search, batch-vs-single put equivalence, atomicity of failed writes, and pattern-table and causal-rerank persistence across reopen.
- `crates/wdbx-client/tests/uds_roundtrip.rs`: starts `wdbx_server::serve_uds` in-process on a temp socket and drives it through the client.
- `crates/wdbx-cli/tests/cli.rs`: runs the built `wdbx` binary against a temp store. `crates/wdbx-cli/tests/readme_quickstart.rs` runs the README quickstart block (between the `quickstart:begin`/`end` markers) with `sh -eu`; change the README block and that test together.
- `crates/wdbx-server/tests/wdbxd.rs`: runs the built `wdbxd` binary (socket mode, SIGTERM shutdown, TCP without keys).
- Some modules also have unit tests in `#[cfg(test)]` blocks.
