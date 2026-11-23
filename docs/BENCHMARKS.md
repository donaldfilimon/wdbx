# WDBX Observed Benchmarks

- **Host CPU:** Apple M5
- **Git Commit:** `d846bdc`
- **Vector Dim:** 384 (exact parallel sharded cosine top-10)
- **WAL Fsync:** `FsyncPolicy::Never` for raw throughput isolation; durable sync benchmarks are tracked separately.

| Vectors | Shards | Insert (vec/s) | Search (QPS) | p50 (ms) | p99 (ms) |
|---:|---:|---:|---:|---:|---:|
| 10000 | 1 | 74033 | 3554.3 | 0.261 | 0.544 |
| 10000 | 2 | 83662 | 4465.1 | 0.200 | 0.424 |
| 10000 | 4 | 82708 | 5074.3 | 0.195 | 0.279 |
| 10000 | 8 | 85255 | 5927.4 | 0.156 | 0.402 |
| 10000 | 10 | 86863 | 5977.3 | 0.149 | 0.392 |
| 100000 | 1 | 57913 | 340.3 | 2.769 | 4.577 |
| 100000 | 2 | 57388 | 447.3 | 2.137 | 2.765 |
| 100000 | 4 | 61714 | 534.9 | 1.810 | 2.406 |
| 100000 | 8 | 65002 | 614.4 | 1.569 | 2.184 |
| 100000 | 10 | 52376 | 292.9 | 1.926 | 11.589 |

## Universal Scalability Law Fit (100k x 384d)

Model: $C(n) = \frac{n}{1 + \sigma(n-1) + \kappa n(n-1)}$ normalized to $n=1$ QPS.

- Contention ($\sigma$): `0.300000`
- Coherency ($\kappa$): `0.048500`

## CSAPS Section 8.8 Semantic Poisoning Benchmark

- Invalid blocks injected: 1
- Invalid blocks accepted: 0
- Evidence-weighted top-1 is valid current success: true
- Similarity-only baseline top-1 was poisoned/stale: true
- Harmful blocks in top-3 (evidence-weighted vs sim-only): 1 vs 3
