# WDBX Agents Guide

## Repository Overview
`wdbx` is the open-source (`MIT OR Apache-2.0`) provenance-aware episodic and sharded vector substrate (CSAPS/WDBX Rev 2.0).

## Toolchain & Gate
- Rust `1.100.0` stable, edition `2024`, pinned in `rust-toolchain.toml`.
- Verification gate: `./check.sh` (runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo build --workspace --release --locked`).
- Never bypass `./check.sh` or silence warnings workspace-wide.

## Engineering Invariants
1. **Canonical Durability (`cbor-profile-v1`):** Signed durable blocks use deterministic Canonical CBOR (RFC 8949 §4.2, sorted map keys, sorted `parent_hashes`, normalized `-0.0` -> `+0.0`, no NaN/Inf), hashed with `SHA-256`, and signed with `Ed25519`.
2. **Transport vs. Durability:** gRPC/Protobuf (`wdbx-proto` / `wdbxd`) is strictly for IPC/RPC transport; durable block commitments always remain Canonical CBOR bytes.
3. **Integrity != Truth (R8):** Cryptographic signature validity proves origin/integrity/non-modification only, never semantic correctness. Invalid signatures/digests/revoked keys must be rejected deterministically; valid-but-contradicted blocks remain inspectable with explicit evidence breakdown.
4. **Rebuildable Indexes:** Vector and metadata indexes are materialized views rebuildable from signed source records; index roots are verified against source commitments.
5. **Append-Only Rewinds:** `rewind_to` and `rewind_collection` append signed `Revert` records and never silently truncate verified history.
6. **Git Discipline:** Single `main` branch, explicit-path commits (`git commit -- <paths>`), no `git add -A`, no push/remote without explicit owner approval.
