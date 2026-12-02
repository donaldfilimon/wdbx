# WDBX — Wide Distributed Block Exchange

Open-source (`MIT OR Apache-2.0`) provenance-aware episodic memory and sharded vector substrate implementing the CSAPS/WDBX Rev 2.0 specification in Rust (Edition 2024).

## Quickstart

The Rev 2.0 source is prepared for the `candidate/wdbx-rev2` branch. Once that branch is published, clone it directly. If you already have the source, run the build from the checkout root.

```sh
git clone --branch candidate/wdbx-rev2 https://github.com/donaldfilimon/wdbx.git
cd wdbx
```

Install `rustup` and Protocol Buffers (`protobuf-compiler` on Ubuntu or `protobuf` on macOS). Put the rustup shims ahead of any system Rust on your `PATH` so the checkout picks up Rust `1.100.0` from `rust-toolchain.toml`. Build both binaries and move to a fresh directory for the example store.

```sh
cargo build --workspace --release --locked
export PATH="$PWD/target/release:$PATH"
cd "$(mktemp -d)"
```

Then write, search, verify and rewind a store in `./store`. `crates/wdbx-cli/tests/readme_quickstart.rs` runs this block as written on every `./check.sh`.

<!-- quickstart:begin -->
```sh
# Write three notes, each with a 3-d embedding. The third is sealed (encrypted at rest).
wdbx --data-dir ./store put-batch <<'JSON'
[
  {"collection": "notes", "text": "the cat sat on the mat", "vector": [1, 0, 0]},
  {"collection": "notes", "text": "dogs chase cars", "vector": [0, 1, 0]},
  {"collection": "notes", "text": "door code 4321", "vector": [0, 0, 1], "encrypted": true}
]
JSON

# The two notes nearest a query vector. Sealed text is never printed.
wdbx --data-dir ./store search notes --vector '[0.9, 0.1, 0]' --k 2

# Re-check the hash chain and every digest and signature. Exit status 2 with "ok": false means a problem.
wdbx --data-dir ./store verify

# Rewind to the state after the second write. This appends a record; nothing is truncated.
wdbx --data-dir ./store rewind 2 --reason "drop the sealed note"
wdbx --data-dir ./store stats
wdbx --data-dir ./store at 3
```
<!-- quickstart:end -->

`search` prints the cat note first (score 0.99), `verify` reports `"ok": true`, `stats` shows `"total_blocks": 2` after the rewind, and `at 3` still reads the three-note state. In real use the vectors come from your embedding model; `put-batch` takes any dimension as long as one collection and embedder stay consistent.

To use WDBX from Rust instead, open a `wdbx::Db` (or the async `WdbxStore` trait, which `wdbx-client` also implements over gRPC); `crates/wdbx/tests/integration.rs` shows each operation.

## Features
- **Canonical CBOR + Ed25519 Provenance DAG:** Deterministic `cbor-profile-v1` commitments, `SHA-256` content digests, Ed25519 signatures, key rotation/revocation registry (full key history in the WAL), and W3C PROV-DM lineage edges (`Used`, `Generated`, `DerivedFrom`, `Validates`, `Contradicts`, `Supersedes`, `Quarantines`, `Revokes`, `Redacts`).
- **Hash-Chained WAL + MVCC Snapshots:** Single-writer segmented WAL (exclusive store lock held for the store's lifetime) with CRC32 + SHA-256 chaining, torn-tail recovery, checkpoints, and non-blocking `ArcSwap` copy-on-write shard snapshots. Key, blob and checkpoint-adjacent metadata are written atomically and fsynced.
- **Sealed retention and crypto-erasure:** `Encrypted` blocks keep their text in a ChaCha20-Poly1305 sealed blob; per-block keys persist one file per block, wrapped under an owner-only node KEK. `crypto_erase` destroys the key before logging the tombstone, survives crashes (intent marker + reconciliation on open) and works on blocks hidden by rewinds. Only `text` is sealed; embeddings and metadata stay plaintext, and on APFS/SSDs an unlink does not physically scrub bytes.
- **8-Term Evidence-Weighted Retrieval:** Combines semantic cosine similarity with regime compatibility, outcome utility, provenance confidence, reuse risk, staleness, version delta, and constraint delta, while enforcing hard rejection on invalid signatures/digests.
- **Exact and approximate vector search:** exact parallel sharded scan, plus deterministic HNSW (`SearchMode::Approx { ef }`) kept as a rebuildable, never-persisted materialized view outside `index_root_hash`.
- **L2 Anomaly Detection & Selective Write Gate:** Rolling k-NN L2 outlier flagging and multi-factor `p_write` gate.
- **Global & Collection-Scoped Rewinds:** Append-only `RevertGlobal` / `RevertCollection` records and historical `at(seq)` replay.
- **Blob GC:** history-based liveness (rewinds can bring blocks back), dead sealed payloads collected, age floor protects pending uploads.
- **Standalone Server & CLI:** `wdbxd` serves gRPC/Protobuf on a Unix socket (owner-uid only by default) and optional loopback TCP (per-request Ed25519 tokens), with `Health`/`Metrics`, batch writes and graceful checkpoint on SIGINT/SIGTERM. `wdbx` CLI: `verify`, `stats`, `dump`, `rewind`, `at`, `put-batch`, `search`, `gc`, `token`, `replication-key`, `poison-bench`, `pattern-bench`, `bench --usl`.
- **Single-leader read replicas:** `wdbxd --replica-of` follows a leader over an attested WAL stream, storing byte-identical segments; replicas refuse writes. No failover or consensus.

## Operating `wdbxd`

```sh
wdbxd --data-dir ./store                    # Unix socket ./store/wdbx.sock, owner uid only
wdbx --data-dir ./store token keygen --out client.key
wdbx --data-dir ./store token authorize --pubkey <public_key from keygen>
wdbxd --data-dir ./store --listen 127.0.0.1:7878   # TCP: loopback only, tokens required
```

Replica: on the leader, `wdbx --data-dir ./store replication-key` (or the leader's startup line) gives the key to pin:

```sh
wdbxd --data-dir ./replica --socket ./replica.sock \
      --replica-of ./store/wdbx.sock --leader-pubkey <replication_pubkey>
```

A running `wdbxd` holds the store lock, so offline commands (`wdbx stats`, `verify`, …) on the same directory fail with `error: database locked by another writer` until it stops. Read commands on a directory that holds no store fail with `error: no WDBX store at …` rather than creating one. Once a replica is stopped, the read commands (`stats`, `verify`, `dump`, `at`, `search`) work on its directory and the write commands are refused. Unix socket paths must stay under about 104 bytes.

## Verification
```sh
./check.sh
cargo test --workspace --release --locked -- --ignored
```

The second command runs the WAL tail recovery, HNSW recall, and encrypted batch timing tests.

Observed benchmark numbers: `docs/BENCHMARKS.md`. Coverage and known gaps: `docs/SPEC-COVERAGE.md`. Current status and next steps: `docs/STATUS.md`.
