# S41 lookup selection on native Rust and WASM

[Studio acceptance S41](../../../studio-acceptance-v1.json) asks whether
`HybridTable` can honor a simple loop choice within the supplied limits.
The existing selector is opt-in and has no Studio browser command. The
[new example](../../../../../specimen-studio/native/specimen-kernel/examples/lookup_parity.rs)
calls the public Rust `HybridTable::sandbox` and `TunedLookup::find_all`
operations on synthetic populations. The kernel source tree remains
`e86ca548a9570fafc3e8e844306fe28491fdbed8` from the preceding commit
`c1cfc18033230409b02026e9d92aea32c14d7485`. The 163 open C0 rows,
earlier receipts and review decisions are unchanged.

## Reproduce

From `specimen-studio/` with the pinned Rust toolchain, the
`wasm32-unknown-unknown` target, Bun and cached locked dependencies, run

```sh
crew run codex-wdbx-lookup -- nice -n 12 bun scripts/check-lookup-parity.js
```

The [runner](../../../../../specimen-studio/scripts/check-lookup-parity.js)
uses one offline Cargo job. It executes the example natively, then builds
the example for WASM and loads its separate module in Bun. A single test
export returns four bytes as a scalar for each case. No files are copied
into Studio's browser assets. Missing targets or unexpected module imports
fail the check. The runner verifies each result against the named expected
row and compares the two complete arrays. The command emits both
`lookup-parity-v1 S41` observations.

## Observed decisions

The native and WASM results matched for all 12 cases. Each tuple records
the decision code, first-key hits, calls to the raft adapter during trials
and calls during the three selected lookups. Codes 1–5 denote loop,
index, rafts, `BudgetExceeded` and `Cancelled`, respectively.

| Case | Input or control | Decision | Hits | Trial calls | Selected calls |
|---:|---|---|---:|---:|---:|
| 0 | 64 entries in scope | Loop | 43 | 0 | 0 |
| 1 | 65 entries, loop 104 vs index 100 | Loop | 44 | 9 | 0 |
| 2 | Loop 105 vs index 100 | Index | 44 | 9 | 0 |
| 3 | Correct faster raft results | Rafts | 44 | 9 | 3 |
| 4 | Only the first raft result reverses order | Loop | 44 | 9 | 0 |
| 5 | 32 queries | Loop | 44 | 96 | 0 |
| 6 | 33 queries | BudgetExceeded | 0 | 0 | 0 |
| 7 | Empty workload | BudgetExceeded | 0 | 0 | 0 |
| 8 | Zero chunk | BudgetExceeded | 0 | 0 | 0 |
| 9 | 65 workers | BudgetExceeded | 0 | 0 | 0 |
| 10 | Pre-cancelled | Cancelled | 0 | 0 | 0 |
| 11 | Cancelled by the last trial | Cancelled | 0 | 9 | 0 |

For every selected method the test checks all concrete references in
order on two populated keys and one empty key. An extra matching key
belongs to a different population and must never appear. Cancellation
after selection must refuse even an empty result before dispatch. All
actual adapter calls enforce the supplied chunk of 7 and worker count
of 3. Reversing just one answer disqualifies the nominally fastest
strategy even when the hit count remains correct.

The trial clock supplies synthetic elapsed values, including one slow
loop outlier. The search adapter counts dispatches and uses the kernel's
sequential implementation on both targets. This exercise establishes the
selector's behavior on these inputs only. Timing performance, real worker
parallelism, automatic use by Studio, production browser command support,
runtime authorization and independent release qualification are outside
its scope.
