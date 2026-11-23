# WDBX Observed Benchmarks

- **Host CPU:** Apple M5
- **Git Commit:** `af9d981`
- **Vector Dim:** 384 (exact parallel sharded cosine top-10)
- **WAL Fsync:** `FsyncPolicy::Never` for raw throughput isolation; durable sync benchmarks are tracked separately.

| Vectors | Shards | Insert (vec/s) | Search (QPS) | p50 (ms) | p99 (ms) |
|---:|---:|---:|---:|---:|---:|
| 10000 | 1 | 80015 | 3526.4 | 0.271 | 0.491 |
| 10000 | 2 | 91293 | 6044.8 | 0.151 | 0.316 |
| 10000 | 4 | 100480 | 6130.0 | 0.154 | 0.278 |
| 10000 | 8 | 101644 | 6972.1 | 0.139 | 0.216 |
| 10000 | 10 | 105063 | 7574.5 | 0.124 | 0.236 |
| 100000 | 1 | 60601 | 371.8 | 2.625 | 3.619 |
| 100000 | 2 | 59962 | 492.7 | 1.993 | 2.349 |
| 100000 | 4 | 61907 | 498.7 | 1.950 | 4.303 |
| 100000 | 8 | 67789 | 588.0 | 1.668 | 1.998 |
| 100000 | 10 | 69769 | 580.7 | 1.697 | 2.182 |

## Universal Scalability Law Fit (100k x 384d)

Model: $C(n) = \frac{n}{1 + \sigma(n-1) + \kappa n(n-1)}$ normalized to $n=1$ QPS.

- Contention ($\sigma$): `0.600000`
- Coherency ($\kappa$): `0.000000`

## CSAPS Section 8.8 Semantic Poisoning Benchmark

- Invalid blocks injected: 1
- Invalid blocks accepted: 0
- Evidence-weighted top-1 is valid current success: true
- Similarity-only baseline top-1 was poisoned/stale: true
- Harmful blocks in top-3 (evidence-weighted vs sim-only): 1 vs 3
