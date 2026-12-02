# WDBX main integration and follow-up

- [x] Reconcile crypto, MVCC, and replica-test changes with their owners. Review retry behavior for a repeated request and a request whose previous outcome is unknown.
- [x] Run `./check.sh` and `cargo test --workspace --release --locked -- --ignored` against the selected tree. Record separate results for recall, encrypted batch timing, and WAL tail recovery.
- [x] Record the landed revision in the handoff and use it as the WDBX input for ABI and Abbey gates.
- [ ] Make the release-only checks reproducible from a clean checkout. Record the command, toolchain, elapsed time, and input revision. Keep external quorum qualification open until the actual daemon path is exercised.

Source landed at `6fc9031`. The workspace gate and all three release-only checks passed. The replica retry coverage includes an already committed prefix and reopening after a torn WAL tail. Same-handle recovery after an append or sync error needs separate fault-injection coverage before it can be qualified.
