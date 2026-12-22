# Repository Guidelines

## Commands

Put the pinned rustup toolchain (`rust-toolchain.toml`, 1.99.1, edition 2024) and
`/usr/bin` before Homebrew/Swiftly compiler shims. Keep test stdin at EOF.

- Check: `bash tools/check.sh` (instructions, `.rs` size limit, format, Clippy,
  Python witness suites, workspace tests). CI runs the same script.
- Focused: `cargo test --locked -p abi-wdbx < /dev/null`; add `--test <file> <name>`
  for one integration test.
- Build: `cargo build --locked --workspace`.

## Layout

`crates/` holds the five-crate substrate; each crate's `src/` and `tests/` own
implementation and contracts. `tools/` holds gates and independent witnesses.
`docs/` holds format and evidence rules. `specimen-studio/` is a separate
browser/native workspace with its own `AGENTS.md` and checks; root checks do not
qualify it.

## Active plan

`docs/plans/2026-10-27-wdbx-finish-tranche.md` (see its "Remaining work" table).

## Rules and hazards

Read the relevant sections of [docs/agent-guide.md](docs/agent-guide.md) before
changing a subsystem.

- WDBX owns durable episodic trust, supersession, contradiction, quarantine and deletion semantics. Public source does not make live stores public. Never use the user's live store in tests.
- Retain the five-crate dependency layering. This workspace has no runtime dependency back into ABI/Abbey; consumers use it as the adjacent `../wdbx` checkout. Do not mix Git and path identities of shared crates.
- Read the guide's Gates, Persistence Boundaries and Contract Corpus before storage changes. Preserve format versions, independent cross-language oracles, golden fixtures, exact golden-regeneration opt-ins, locks, recovery and evidence limits.
- Default checks do not qualify optional FHE features or production, distributed or accelerator capabilities. Read Claims and Evidence / Completion Contracts before making claims.
- Company consolidation is staged. Source availability, relocation and successful builds do not qualify LYLX replacement. Preserve history, aliases and remotes until retirement conditions pass.

## Style and tests

Use rustfmt, `snake_case` modules/functions and `PascalCase` types; keep public
contracts. Rust has `#[test]` units and package integration suites; Python
`unittest` suites under `tools/tests/` validate cross-language witnesses. Name
tests after observable behavior and cover affected failure paths. Use isolated
fixtures and report executed checks and skips.
