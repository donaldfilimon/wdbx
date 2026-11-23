# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`AGENTS.md` is the canonical repo guide (toolchain, gate, engineering invariants, git discipline); read it first. This file adds commands and architecture context.

## Commands

Toolchain is pinned to Rust `1.100.0` (edition 2024) via `rust-toolchain.toml`. `wdbx-proto` compiles `proto/wdbx.proto` at build time, so `protoc` must be on `PATH`.

```sh
./check.sh                                   # the required gate: fmt --check, clippy -D warnings, tests, release build
cargo test -p wdbx --locked                  # one crate
cargo test -p wdbx --test integration --locked torn_tail   # one integration test by name filter
cargo test -p wdbx --lib retrieval:: --locked              # unit tests in one module
cargo test -p wdbx-client --test uds_roundtrip --locked    # server/client gRPC round trip over a Unix socket
cargo bench -p wdbx --bench search           # criterion benchmark
cargo run -p wdbx-cli -- --help              # `wdbx` CLI: verify, stats, dump, rewind, at, poison-bench, pattern-bench, bench
cargo run -p wdbx-server -- --help           # `wdbxd` daemon (UDS, optional loopback TCP via --listen)
```

Both binaries take `--data-dir` (env `WDBX_HOME`, default `~/Library/Application Support/wdbx`). Use a temp dir when experimenting so you never touch a real store.

## Architecture

Workspace crates and dependency direction: `wdbx` (core library, everything real lives here) ← `wdbx-proto` (tonic/prost types, transport only) ← `wdbx-server` (`wdbxd`) and `wdbx-client`; `wdbx-cli` depends only on `wdbx` and opens the store directly.

**One trait, two backends.** `store::WdbxStore` is the async API. `EmbeddedStore` wraps an in-process `Arc<Db>`; `wdbx-client` implements the same trait over gRPC to `wdbxd`. Adding an operation means touching `Db`, the trait, `EmbeddedStore`, `wdbx.proto`, the server handler, and the client, and the `uds_roundtrip` test should cover it.

**Write path (`mvcc.rs::Db`).** A single writer `Mutex<WriterState>` holds the WAL writer, key registry, the in-memory record list and per-block encryption keys. A write: builds and signs a `WDBXBlock` (canonical CBOR → SHA-256 → Ed25519, see `cbor.rs`/`crypto.rs`), clones the current `Snapshot`, applies the change, appends a `WalPayload` record to the WAL, then publishes the new snapshot through `ArcSwap`. Readers call `Db::snapshot()` and never block on the writer. `put_blocks_batch` signs in parallel with rayon once a batch reaches 64 drafts. `Encrypted` retention seals the text with ChaCha20-Poly1305 into a blob and keeps the key only in memory, which is what makes `crypto_erase` possible.

**Durability and recovery.** On-disk layout under the data dir: `wal/` (segmented, advisory-locked, CRC32 plus a SHA-256 hash chain, torn tails truncated on open; `wal.rs`), `checkpoints/` (snapshot images; `checkpoint.rs`), `blobs/` (content-addressed by digest; `blobs.rs`), `keys.cbor` (key registry). `Db::open` loads the latest checkpoint unless a `RevertGlobal` follows it, then replays the remaining WAL via `apply_wal_record_to_snapshot`. `Db::at(seq)` replays history to an earlier point without mutating anything. Rewinds append signed `RevertGlobal`/`RevertCollection` records and never truncate.

**Snapshot and shards (`shard.rs`).** A `Snapshot` holds N `Shard`s (block maps, provenance edges, a per-shard `VectorIndex`), a block→shard index, per-collection sets, and pattern tables. Placement is `xxh3(collection ++ block_id) % num_shards`. `index_root_hash` commits the indexes so `verify` can check that they match their source records.

**Reads.**
- `search.rs`/`index.rs`: exact, parallel cosine/L2 top-k across shards, keyed by `(collection, embedder_id)`.
- `retrieval.rs`: evidence-weighted reranking. The score is semantic similarity plus seven weighted terms (`RetrievalWeights`: regime, utility, provenance, reuse risk, staleness, version delta, constraint delta). Blocks with an invalid signature or digest or a revoked key are hard-excluded with an `ExclusionReason`. Contradicted blocks stay visible with an `EvidenceBreakdown` (integrity is not truth).
- `anomaly.rs`: k-NN L2 outlier report.
- `write_gate.rs`: the `p_write` decision behind `propose_write`.
- `pattern.rs`: separate scoped, authority-tagged pattern tables, persisted through their own WAL kinds and checkpoints.

**Verification.** `Db::verify` re-walks the WAL chain and re-checks every block's digest, signature and key status, then compares the index root. `poison_bench.rs` is the CSAPS §8.8 semantic-poisoning benchmark exposed through `wdbx poison-bench`. `docs/BENCHMARKS.md` records observed numbers tied to a commit; rerun and update it rather than editing figures by hand.

## Tests

- `crates/wdbx/tests/integration.rs`: end-to-end behaviour of `Db`. It covers WAL tamper and torn-tail recovery, signature/revocation checks in `verify`, global and collection rewinds, brute-force oracle parity for search, batch-vs-single put equivalence, atomicity of failed writes, and pattern-table and causal-rerank persistence across reopen.
- `crates/wdbx-client/tests/uds_roundtrip.rs`: starts `wdbx_server::serve_uds` in-process on a temp socket and drives it through the client.
- Some modules also have unit tests in `#[cfg(test)]` blocks.
