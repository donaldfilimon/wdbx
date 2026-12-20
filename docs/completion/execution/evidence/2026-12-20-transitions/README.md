# Studio state transitions on native Rust and WASM

This replay covers the specific S24, S32 and S36 examples in
[Studio acceptance](../../../studio-acceptance-v1.json) on the unchanged
Studio code at `ad896681a39a1d50d32cfa8626d0b7fb1f488c8e`. The only
additions are this note and the three linked test inputs. All 163 rows
retain their original C0 status. The [S16 and S28 proposal](../2026-12-20-cycle/README.md)
and [S18 and S37 replay](../2026-12-20-trace-idle/README.md) keep their
original source and receipt identities.

## Reproduce

Run from `specimen-studio/` using the pinned Rust toolchain, Bun and the
existing offline dependencies. Each test uses synthetic data. The
[native suite](../../../../../specimen-studio/native/specimen-core/tests/state_transitions.rs)
uses the real native host, the Rust kernel and disposable WDBX stores.
It commits each transition under the current store revision, closes and
reopens the store, and verifies the persisted state. The
[WASM suite](../../../../../specimen-studio/tests/state-transitions.test.js)
calls Studio's in-process kernel client with worker dispatch disabled and
restores serialized JSON through Studio validation.

```sh
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true RUST_TEST_THREADS=1
unset UPDATE_GOLDEN
crew run codex-wdbx-transitions -- nice -n 12 sh scripts/pinned-cargo.sh test --locked --offline -p specimen-core --test state_transitions -- --nocapture --test-threads=1
crew run codex-wdbx-transitions -- nice -n 12 bun run build:wasm
crew run codex-wdbx-transitions -- nice -n 12 bun test tests/state-transitions.test.js
```

Each suite independently checks the [versioned expected observations](../../../../../specimen-studio/conformance/state-transitions-v1.json).
Compare the JSON after the three `state-transitions-v1 Sxx` markers in
the full logs. Generated identifiers, wall times and complete specimen
encodings are outside this comparison.

## S24. ATP release and recharge

Both hosts reuse the S28 sensor with strength 5. A synthetic clock
controls the ATP input to the production cycle. The paired trials run
with jitter enabled and disabled. The votes differ in jitter while the
persisted ATP states agree. Each step also exercises pre-cancellation.

| Elapsed ms | Intensity | Valence | Cooldown deadline in ms from start |
|---:|---:|---:|---:|
| 0 | 0.700000000 | 0.100000000 | 0 |
| 0 | 0.450000000 | 0.200000000 | 30,000 |
| 0 | 0.450000000 | 0.200000000 | 30,000 |
| 29,999 | 0.380918892 | 0.169297286 | 30,000 |
| 30,000 | 0.580916776 | 0.269296345 | 30,000 |

Both hosts observed the same sequence. The tests check charge and
exponential decay against the unrounded values. The printed intensity
and valence are rounded to billionths. One millisecond before expiry
only decay applies. The first eligible cycle adds 0.2 and 0.1.

## S32. Conserving alternatives

Both hosts reused the S37 five-against-four pair. Shuffled and reversed
alternatives produced the same mapping from w0–w3 to d0–d3. Only w0
remixed, w4 retired, and the donor and remaining actions stayed intact.
Marking the tail remixed or removing a viable match retained all five
alternatives with no mutation. Cleanup preserved the resulting nodes
and history. Editing a mapping to repeat a donor produced
`MalformedSave`. The native store still contained the previous revision's
specimen on reopening. Browser coverage is JSON validation only.

## S36. Inhibition after cleanup

The local v1 rules use ordered pattern and action pairs. After removal
and cleanup, both hosts rejected the original addition and the two
specified aliases. They accepted changed order, answer, negation,
operand and role controls. Entry insertion rejected the original and
accepted a changed answer. A later alternative with a changed policy
string still triggered inhibition. A second rule with an unknown
version returned `UnresolvedInhibition` even after the first rule matched.

Coverage is limited to the Studio v1 additions and answers. Arbitrary
language equivalence, held-out semantic quality, field durability,
browser disk persistence, desktop UI interaction, independent release
review and full qualification remain outside these checks.
