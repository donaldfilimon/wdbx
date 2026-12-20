# Studio behavior observations on 2026-12-20 UTC

The working revision began at `ba4eca78145938510fed1266e9b3d2f3e4e1b057`. All
fixtures are synthetic. A second reviewer examined the source changes and
test cases, including the updated Compose progress path, and independently
confirmed the four source digests below. The observations do not change any
qualification or promote any requirement. The frozen register still has 163
open C0 requirements with unknown qualification test results.

## Direct checks

Paths in this section start at `specimen-studio/`. Kernel paths start at
`native/specimen-kernel/`.

| Case | Running code and checks | Observed behavior and limits |
|---|---|---|
| S16 | Kernel `src/engine/resources.rs` and `tests/cycle_acceptance.rs` | Input and action keys resolve independently. Reordered records, missing sides and an irrelevant same-bucket original give the expected support and output. |
| S18 | Same paths, `src/engine.rs` and Studio `tests/resource-trace.test.js` | Support probes use ID buckets. Thesaurus and chargebook use sorted normalized terms. An empty fixture reports zero candidates. Both four and 1,024 records yield six visits and one node comparison. Visits count candidates examined **after** building the per-cycle snapshot index. They exclude index construction and are not latency or global cost measurements. The live Compose field does not enter saved history. |
| S24 | Kernel `src/engine.rs` and `tests/cycle_acceptance.rs` | Jitter-on and jitter-off snapshots agree on ATP buildup, release and cooldown. JSON round trips and clock advances to 29,999 and 30,000 ms check decay and first eligible recharge. This exercises serialized state in memory. |
| S28 | Same tests and `src/mutate.rs` | Deterministic landed and missed negative feedback trials below and at maximum strength distinguish jitter eligibility. Both hard and soft attachments keep their mode. |
| S32 | Kernel `src/engine/alignment.rs`, `src/engine.rs`, `src/mutate.rs` and `tests/growth_acceptance.rs` | The shuffled five-to-four fixture reproduced loss of a remixed tail by array position and a missing mapping. Matching now uses immutable reference order, exact rational literal scores, optimal assignment through eight slots and deterministic greedy assignment beyond that. Failed matches, structured programs, a remixed tail or unchanged output do not shrink the pool. Mapping and retired refs survive serialization and PHAGY. Duplicate mapping, marker reset and growth using a retired ID fail. The text-v2 engine remixes one eligible slot per event. |
| S36 | Kernel `src/mutate.rs` and `tests/growth_acceptance.rs` | Local Studio uses the public v1 arithmetic subset of inhibition contract v2. The prior exact-pair check admitted 2 + 2 returning 4 after inhibiting the word forms. Node insertion, explicit alternatives, added entries and remix now consult the pair rule. Changed operands, order, roles or negation do not collapse. Unknown table versions refuse growth even after an earlier matching row. Other pairs retain exact comparison. This does not establish private commitments or arbitrary semantic equivalence. |
| S37 | Studio `app/state/use-studio.ts`, `app/state/idle-maintenance.ts` and `tests/idle-maintenance.test.js` | Controlled timers exercise fresh delays, both coin outcomes, pause and resume, rejection, no overlapping job and cleanup. A stale browser proposal is discarded. A successful native operation advances the authoritative snapshot and explicitly warns when the foreground change must be repeated. The race check exercises the handler with supplied outcomes. |
| S41 | Kernel `src/identity/sandbox.rs`, `src/identity/mod.rs` and `tests/lookup_sandbox.rs` | The opt-in HybridTable API compares identical ordered query results before ranking median times. Under five percent the loop wins, at five percent the faster index wins. Incomplete worker results lose. Small populations avoid dispatch. Tests cover cancellation and invalid limits. Injected timings demonstrate decisions only. Existing default table and text-v2 dispatch retain their prior behavior. |

## Review of the current references

Measured counts cover only SHA-256 fields of the four named kernel paths.

| Kernel path | Changed fields | Reviewed SHA-256 |
|---|---:|---|
| `Cargo.toml` | 1 | `ba07fffa1c9a7459f0538657b22c3d7dd5074212f1cb6631785d029d09f292dc` |
| `src/engine.rs` | 69 | `48bdfe4c1587c5321be93e02700d1486353e6d94d6103130979455b78c9cd410` |
| `src/identity/mod.rs` | 34 | `4fa00557e5ea36ae30a0025e3950123ac8a14e2b5bda0f670d4cc8bb602f5234` |
| `src/mutate.rs` | 59 | `0b00de2c4e7db80811814a092743757b492fde07b1e810658ce22e08d61210bd` |

The manifest adds a direct dependency on the previously locked
`num-rational 0.4.2`. The only changed Studio lockfile line adds that dependency
to the kernel. Current references now depend on these additional sources.

| Additional kernel source | SHA-256 |
|---|---|
| `src/engine/alignment.rs` | `8b1f3b13d6c738d7daa727965e5c5824ccda0e56add9aec89f6a69c23ba4f9c5` |
| `src/engine/resources.rs` | `475701cf13e90e206a520bb65bb5bcc9d700f18d50e78090803f4309764a976f` |
| `src/identity/sandbox.rs` | `cbf1515add8be249d802b354360edd34c3989b08103e6753e39a7375fdf3dcd9` |

Recursive comparison against the starting revision found 107 inspected and
56 implementation reference changes across 55 candidate and nine gap rows.
No other fields changed. The resulting register SHA-256 is
`92e89d7d852f7fd6904456562c26d9579b25d3094dd088f81a638e0ee183ebaf`.
Historical observations, path catalogs, contract pins, blockers, previous
receipts and all conformance golden files are unchanged.

## Reproduction

Run from Studio with the pinned toolchain. Observed results on this revision
were obtained with a single Cargo build job.

- `bun run test:native` passed 361 tests. The qualified-GPU test was ignored.
  The earlier persistent resource trace failed three fixed-host digest probes.
  Moving the count to live progress restored all three original goldens. The
  host reported debug stripping warnings for rust-objcopy and a future Rust
  compatibility warning for the existing block dependency.
- `bun run check` passed type, lint, WASM, 230 Bun tests and build steps.
  The WASM probes also matched the original golden digests. The bundler
  reported unknown static route classification.
- `sh scripts/pinned-cargo.sh clippy --locked -p specimen-kernel --all-targets -- -D warnings`
  and `sh scripts/pinned-cargo.sh fmt --check -p specimen-kernel` passed.
- From the repository root both `python3 tools/check_completion.py` and
  `python3 tools/check_completion_execution.py` passed. All 33 tests passed
  under `python3 -m unittest discover -s tools/tests -p test_check_completion_execution.py`.

Desktop UI behavior, installed packages, GPU execution, deployed consumers,
full scheduler fairness, physical erasure and external platform qualification
remain outside these checks.
