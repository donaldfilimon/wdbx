# WDBX main integration and follow-up

- [x] Reconcile crypto, MVCC, and replica-test changes with their owners. Review retry behavior for a repeated request and a request whose previous outcome is unknown.
- [x] Run `./check.sh` and `cargo test --workspace --release --locked -- --ignored` against the selected tree. Record separate results for recall, encrypted batch timing, and WAL tail recovery.
- [x] Record the landed revision in the handoff and use it as the WDBX input for ABI and Abbey gates.
- [x] Record reproducible release-only checks and qualify the retained opt-in quorum candidate on its actual daemon path.
- [ ] Review and rebase the optional quorum candidate before any canonical integration or production qualification.

Source landed at `6fc9031`. The workspace gate and all three release-only checks passed. The replica retry coverage includes an already committed prefix and reopening after a torn WAL tail. The same-handle I/O failure case is covered below.

## Follow-up verification

- Source `da3f727` passed `CARGO_BUILD_JOBS=1 ./check.sh`. The segment-roll fixture forces an error after a valid prefix is written, verifies a same-handle WAL retry cannot change it, then reopens and appends the missing suffix. The fence covers further WAL writes and flushes. Higher-level operations may stage data before reaching the WAL.
- From a clean checkout at `da3f727`, use the pinned Rust 1.100.0 toolchain and run `CARGO_BUILD_JOBS=1 cargo test --workspace --release --locked -- --ignored`. The observed run took 154.96 seconds and all three release-only tests passed.
- A separate retained Rust quorum overlay built and passed the actual two-gateway test against a disposable three-voter mTLS etcd cluster. The old writer fence was rejected and three voters returned matching bytes. This is evidence for the tested overlay and fixture. The current canonical daemon ships the existing single-node and asynchronous replica paths.
