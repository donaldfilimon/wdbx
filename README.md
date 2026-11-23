# WDBX — Wide Distributed Block Exchange

Open-source (`MIT OR Apache-2.0`) provenance-aware episodic memory and sharded vector substrate implementing the CSAPS/WDBX Rev 2.0 specification in Rust (Edition 2024).

## Features
- **Canonical CBOR + Ed25519 Provenance DAG:** Deterministic `cbor-profile-v1` commitments, `SHA-256` content digests, Ed25519 signatures, key rotation/revocation registry, and W3C PROV-DM lineage edges (`Used`, `Generated`, `DerivedFrom`, `Validates`, `Contradicts`, `Supersedes`, `Quarantines`, `Revokes`, `Redacts`).
- **Hash-Chained WAL + MVCC Snapshots:** Single-writer advisory-locked segmented WAL with CRC32 + SHA-256 chaining, torn-tail recovery, checkpoints, and non-blocking `ArcSwap` copy-on-write shard snapshots.
- **8-Term Evidence-Weighted Retrieval:** Combines semantic cosine similarity with regime compatibility, outcome utility, provenance confidence, reuse risk, staleness, version delta, and constraint delta, while enforcing hard rejection on invalid signatures/digests.
- **L2 Anomaly Detection & Selective Write Gate:** Rolling k-NN L2 outlier flagging and multi-factor `p_write` gate.
- **Global & Collection-Scoped Rewinds:** Append-only `RevertGlobal` / `RevertCollection` records and historical `at(seq)` replay.
- **Standalone Server & CLI:** `wdbxd` (Unix socket & loopback gRPC/Protobuf) and `wdbx` CLI (`verify`, `stats`, `dump`, `rewind`, `at`, `poison-bench`, `bench --usl`).

## Verification
```sh
./check.sh
```
