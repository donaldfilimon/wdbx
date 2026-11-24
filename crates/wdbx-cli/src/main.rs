use clap::{Parser, Subcommand};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;
use wdbx::{
    BlockDraft, Db, DbOptions, FsyncPolicy, IndexHit, Metric, SearchMode, current_unix_ms,
    run_pattern_benchmark, run_poison_benchmark,
};

#[derive(Debug, Parser)]
#[command(
    name = "wdbx",
    about = "WDBX provenance-aware episodic & vector store CLI"
)]
struct Cli {
    #[arg(long, env = "WDBX_HOME")]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum TokenCmd {
    /// Generate a client key (owner-only file) and print its id and public key.
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
    /// Allow a client public key (hex) to call `wdbxd`. Takes effect without a restart.
    Authorize {
        #[arg(long)]
        pubkey: String,
        #[arg(long, default_value = "")]
        label: String,
        /// Allowlist file (default `<data-dir>/authorized_keys.cbor`).
        #[arg(long)]
        keys: Option<PathBuf>,
    },
    /// Remove a key id from the allowlist.
    Revoke {
        key_id: String,
        #[arg(long)]
        keys: Option<PathBuf>,
    },
    /// List authorized keys.
    List {
        #[arg(long)]
        keys: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Re-check the WAL hash chain and every block's digest, signature and key; exit 2 on issues
    /// (a usage error also exits 2, before anything is checked and with nothing on stdout).
    Verify {
        /// First WAL seq to check (needs `--to`; default: the whole log).
        #[arg(long, requires = "to")]
        from: Option<u64>,
        /// Last WAL seq to check (needs `--from`).
        #[arg(long, requires = "from")]
        to: Option<u64>,
    },
    /// Print head seq, hashes, shard and block counts as JSON.
    Stats,
    /// List WAL records (seq, time, kind, hash prefix) in a seq range.
    Dump {
        #[arg(long, default_value_t = 1)]
        from: u64,
        /// Last seq to list (default: the head, so the whole log).
        #[arg(long)]
        to: Option<u64>,
    },
    /// Return the store (or one collection) to its state at `seq` by appending a signed record.
    Rewind {
        /// WAL seq whose state to return to.
        seq: u64,
        /// Rewind only this collection.
        #[arg(long)]
        collection: Option<String>,
        /// Why, recorded in the rewind record.
        #[arg(long)]
        reason: String,
    },
    /// Summarise the store as it was at WAL seq `seq`, without changing anything.
    At { seq: u64 },
    /// Atomically write a batch of simple drafts read as a JSON array from stdin. Each item:
    /// `{"collection", "text", "vector"?, "embedder_id"?, "created_at_utc_ms"?, "encrypted"?}`.
    PutBatch,
    /// Print the `k` blocks nearest to a query vector (exact cosine) as one line of JSON.
    /// Sealed (`Encrypted`) blocks are listed without their text.
    Search {
        collection: String,
        /// Query vector as a JSON array of numbers, for example `'[0.9, 0.1, 0]'`.
        #[arg(long)]
        vector: String,
        /// Embedder id the vectors were written with (`put-batch` uses `default`).
        #[arg(long, default_value = "default")]
        embedder: String,
        #[arg(long, default_value_t = 5)]
        k: usize,
    },
    /// Remove blobs no WAL record references (and sealed payloads of erased blocks).
    Gc {
        /// Keep unreferenced blobs younger than this, so pending uploads survive.
        #[arg(long, default_value_t = 3600)]
        min_age_secs: u64,
    },
    /// Manage client keys for authenticated `wdbxd` access.
    Token {
        #[command(subcommand)]
        cmd: TokenCmd,
    },
    /// Print this store's replication public key (creating it on first use) for replicas to pin.
    ReplicationKey,
    /// Run the CSAPS 8.8 semantic-poisoning benchmark in a temp store; exit 3 if an invalid block is accepted.
    PoisonBench,
    /// Run the pattern-table checks in a temp store; exit 4 if one fails.
    PatternBench,
    /// Measure insert and search throughput in temp stores (10k and 100k x 384 vectors).
    Bench {
        /// Sweep shard counts 1, 2, 4, 8, 10 and fit the Universal Scalability Law.
        #[arg(long)]
        usl: bool,
        /// Write the results as a Markdown report to this path.
        #[arg(long)]
        out_doc: Option<PathBuf>,
    },
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let dir = cli.data_dir.unwrap_or_else(default_wdbx_home);

    match cli.cmd {
        Cmd::Verify { from, to } => {
            let db = open_existing_store(&dir)?;
            let range = match (from, to) {
                (Some(a), Some(b)) => {
                    let head = db.stats().head_seq;
                    if a == 0 || a > b || b > head {
                        return Err(format!(
                            "verify range {a}..={b} is empty or past the head (seqs run 1..={head})"
                        )
                        .into());
                    }
                    Some((a, b))
                }
                _ => None,
            };
            let rep = db.verify(range)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            if !rep.ok {
                std::process::exit(2);
            }
        }
        Cmd::PutBatch => {
            let items: Vec<SimpleDraft> = serde_json::from_reader(std::io::stdin().lock())?;
            let now = current_unix_ms();
            let drafts = items.into_iter().map(|d| d.into_draft(now)).collect();
            let db = open_store(&dir)?;
            let blocks = db.put_blocks_batch(drafts)?;
            let out: Vec<serde_json::Value> = blocks
                .iter()
                .map(|b| {
                    serde_json::json!({
                        "block_id": hex::encode(b.block_id),
                        "seq": b.seq,
                        "collection": b.collection,
                    })
                })
                .collect();
            println!("{}", serde_json::json!({ "blocks": out }));
        }
        Cmd::Search {
            collection,
            vector,
            embedder,
            k,
        } => {
            let query: Vec<f32> = serde_json::from_str(&vector)
                .map_err(|e| format!("--vector must be a JSON array of numbers: {e}"))?;
            if let Some(bad) = query.iter().position(|x| !x.is_finite()) {
                return Err(format!(
                    "--vector must contain finite numbers; element {bad} is not finite as an f32"
                )
                .into());
            }
            let db = open_existing_store(&dir)?;
            let hits = db.search_vectors(&collection, &embedder, &query, Metric::Cosine, k)?;
            let out: Vec<serde_json::Value> = hits.iter().map(|h| hit_json(&db, h)).collect();
            println!("{}", serde_json::json!({ "hits": out }));
        }
        Cmd::Gc { min_age_secs } => {
            let db = open_existing_store(&dir)?;
            let removed = db.gc_blobs(std::time::Duration::from_secs(min_age_secs))?;
            println!("{}", serde_json::json!({ "removed": removed }));
        }
        Cmd::Token { cmd } => run_token(cmd, &dir)?,
        Cmd::ReplicationKey => {
            // Created only under the store lock, so a running wdbxd's key is never replaced.
            let id = if dir.join("replication.key").exists() {
                wdbx::replica::ReplicationIdentity::load_or_create(&dir)?
            } else {
                // Only a real leader store gets a key: a mistyped --data-dir is an error, and a
                // replica's directory is refused by the writable open.
                open_existing_store(&dir)?;
                let _db = Db::open(&dir, DbOptions::default())?;
                wdbx::replica::ReplicationIdentity::load_or_create(&dir)?
            };
            println!(
                "{}",
                serde_json::json!({ "replication_pubkey": hex::encode(id.public_key()) })
            );
        }
        Cmd::Stats => {
            let db = open_existing_store(&dir)?;
            let st = db.stats();
            println!("{}", serde_json::to_string_pretty(&st)?);
        }
        Cmd::Dump { from, to } => {
            let db = open_existing_store(&dir)?;
            let head = db.stats().head_seq;
            let to = to.unwrap_or(head);
            if head > 0 && (from == 0 || from > to || to > head) {
                return Err(format!(
                    "dump range {from}..={to} is empty or past the head (seqs run 1..={head})"
                )
                .into());
            }
            let recs = db.records_slice(from, to)?;
            for r in recs {
                println!(
                    "seq={} ts={} kind={:?} hash={}",
                    r.seq,
                    r.ts_ms,
                    r.kind,
                    hex::encode(&r.hash[..8])
                );
            }
        }
        Cmd::Rewind {
            seq,
            collection,
            reason,
        } => {
            let db = open_existing_store(&dir)?;
            let new_seq = if let Some(col) = collection {
                db.rewind_collection(col, seq, reason)?
            } else {
                db.rewind_to(seq, reason)?
            };
            println!("rewound via appended WAL seq={new_seq}");
        }
        Cmd::At { seq } => {
            let db = open_existing_store(&dir)?;
            let snap = db.at(seq)?;
            println!(
                "snapshot at seq={} blocks={} vectors={} root={}",
                snap.seq,
                snap.total_blocks(),
                snap.total_vectors(),
                hex::encode(&snap.index_root_hash()[..8])
            );
        }
        Cmd::PoisonBench => {
            let rep = run_poison_benchmark()?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            if rep.invalid_blocks_accepted > 0 {
                std::process::exit(3);
            }
        }
        Cmd::PatternBench => {
            let rep = run_pattern_benchmark()?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            if !rep.all_checks_passed {
                std::process::exit(4);
            }
        }
        Cmd::Bench { usl, out_doc } => {
            run_bench_suite(usl, out_doc)?;
        }
    }
    Ok(())
}

fn run_bench_suite(usl: bool, out_doc: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let shards_list = if usl { vec![1, 2, 4, 8, 10] } else { vec![4] };
    let sizes = [10_000usize, 100_000usize];
    let dim = 384usize;
    let queries_count = 50usize;

    let mut rows = Vec::new();
    let mut usl_points: Vec<(f64, f64)> = Vec::new(); // (shards, throughput_qps)

    for &n_vecs in &sizes {
        // Generate deterministic dataset once per size
        let mut vecs = Vec::with_capacity(n_vecs);
        for i in 0..n_vecs {
            let mut v = vec![0.0f32; dim];
            for (d, slot) in v.iter_mut().enumerate() {
                let seed = ((i * 131 + d * 17) % 1000) as f32 / 1000.0;
                *slot = seed - 0.5;
            }
            vecs.push(v);
        }
        let mut queries = Vec::with_capacity(queries_count);
        for q_idx in 0..queries_count {
            let mut q = vec![0.0f32; dim];
            for (d, slot) in q.iter_mut().enumerate() {
                let seed = ((q_idx * 97 + d * 31) % 1000) as f32 / 1000.0;
                *slot = seed - 0.5;
            }
            queries.push(q);
        }

        for &n_shards in &shards_list {
            let tmp = tempfile::tempdir()?;
            let db = Db::open(
                tmp.path(),
                DbOptions {
                    num_shards: n_shards,
                    fsync_policy: FsyncPolicy::Never,
                    checkpoint_interval: 0,
                    ..Default::default()
                },
            )?;
            let now = current_unix_ms();
            let t_ins = Instant::now();
            for (chunk_idx, chunk) in vecs.chunks(1000).enumerate() {
                let mut batch = Vec::with_capacity(chunk.len());
                for (offset, vec) in chunk.iter().enumerate() {
                    let i = chunk_idx * 1000 + offset;
                    let mut draft = BlockDraft::simple("bench", format!("item-{i}"), now);
                    draft.state_summary.reservoir_embedding = Some(vec.clone());
                    draft.state_summary.embedder_id = Some("bench384".into());
                    batch.push(draft);
                }
                db.put_blocks_batch(batch)?;
            }
            db.flush()?;
            let ins_secs = t_ins.elapsed().as_secs_f64();
            let ins_rate = (n_vecs as f64) / ins_secs.max(1e-9);

            // Warm up
            let _ = db.search_vectors("bench", "bench384", &queries[0], Metric::Cosine, 10)?;

            let mut latencies_us = Vec::with_capacity(queries_count);
            let t_search = Instant::now();
            for q in &queries {
                let t0 = Instant::now();
                let _ = db.search_vectors("bench", "bench384", q, Metric::Cosine, 10)?;
                latencies_us.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            let total_search_secs = t_search.elapsed().as_secs_f64();
            let qps = (queries_count as f64) / total_search_secs.max(1e-9);
            latencies_us.sort_by(|a, b| a.total_cmp(b));
            let p50 = latencies_us[latencies_us.len() / 2];
            let p99 = latencies_us
                [((latencies_us.len() as f64 * 0.99) as usize).min(latencies_us.len() - 1)];

            println!(
                "n={n_vecs} shards={n_shards} insert={ins_rate:.0} vec/s qps={qps:.1} p50={p50:.3}ms p99={p99:.3}ms"
            );
            rows.push((n_vecs, n_shards, ins_rate, qps, p50, p99));
            if n_vecs == 100_000 {
                usl_points.push((n_shards as f64, qps));
            }
        }
    }

    let (sigma, kappa) = if usl && usl_points.len() >= 3 {
        fit_usl(&usl_points)
    } else {
        (0.0, 0.0)
    };
    if usl {
        println!("USL fit on 100k x 384d: sigma={sigma:.6}, kappa={kappa:.6}");
    }

    let approx_rows = run_approx_bench(dim)?;

    let poison = run_poison_benchmark()?;
    println!("Poison bench: {}", serde_json::to_string(&poison)?);

    if let Some(doc_path) = out_doc {
        if let Some(parent) = doc_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let commit = std::process::Command::new("git")
            .args(["rev-parse", "--short", "HEAD"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_else(|| "uncommitted".into());
        let commit = commit.trim();
        let cpu = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_else(|| "unknown".into());
        let cpu = cpu.trim();

        let mut md = String::new();
        md.push_str("# WDBX Observed Benchmarks\n\n");
        md.push_str(&format!("- **Host CPU:** {cpu}\n"));
        md.push_str(&format!("- **Git Commit:** `{commit}`\n"));
        md.push_str("- **Vector Dim:** 384 (exact parallel sharded cosine top-10)\n");
        md.push_str("- **WAL Fsync:** `FsyncPolicy::Never` for raw throughput isolation; durable sync benchmarks are tracked separately.\n\n");
        md.push_str("| Vectors | Shards | Insert (vec/s) | Search (QPS) | p50 (ms) | p99 (ms) |\n");
        md.push_str("|---:|---:|---:|---:|---:|---:|\n");
        for (n, s, ins, qps, p50, p99) in &rows {
            md.push_str(&format!(
                "| {n} | {s} | {ins:.0} | {qps:.1} | {p50:.3} | {p99:.3} |\n"
            ));
        }
        if usl {
            md.push_str(&format!(
                "\n## Universal Scalability Law Fit (100k x 384d)\n\nModel: $C(n) = \\frac{{n}}{{1 + \\sigma(n-1) + \\kappa n(n-1)}}$ normalized to $n=1$ QPS.\n\n- Contention ($\\sigma$): `{sigma:.6}`\n- Coherency ($\\kappa$): `{kappa:.6}`\n"
            ));
        }
        md.push_str("\n## Approximate search (HNSW, M=16, ef_construction=128)\n\n");
        md.push_str("Clustered synthetic data (64 clusters, uniform noise, seeded; queries drawn from the same clusters), 384d cosine top-10, 4 shards. Build is the first approximate query after load (graph built from the snapshot); recall@10 is against exact search over the same queries.\n\n");
        md.push_str("| Vectors | ef | Build (s) | Search (QPS) | p50 (ms) | p99 (ms) | Recall@10 | Exact QPS |\n");
        md.push_str("|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for r in &approx_rows {
            md.push_str(&format!(
                "| {} | {} | {:.2} | {:.1} | {:.3} | {:.3} | {:.3} | {:.1} |\n",
                r.n, r.ef, r.build_secs, r.qps, r.p50, r.p99, r.recall, r.exact_qps
            ));
        }
        md.push_str("\n## CSAPS Section 8.8 Semantic Poisoning Benchmark\n\n");
        md.push_str(&format!(
            "- Invalid blocks injected: {}\n- Invalid blocks accepted: {}\n- Evidence-weighted top-1 is valid current success: {}\n- Similarity-only baseline top-1 was poisoned/stale: {}\n- Harmful blocks in top-3 (evidence-weighted vs sim-only): {} vs {}\n",
            poison.invalid_blocks_injected,
            poison.invalid_blocks_accepted,
            poison.evidence_top1_is_valid_success,
            poison.sim_only_top1_is_poison_or_stale,
            poison.evidence_harmful_in_top3,
            poison.sim_only_harmful_in_top3
        ));
        fs::write(&doc_path, md)?;
        println!("Wrote benchmark report to {}", doc_path.display());
    }
    Ok(())
}

struct ApproxRow {
    n: usize,
    ef: usize,
    build_secs: f64,
    qps: f64,
    p50: f64,
    p99: f64,
    recall: f64,
    exact_qps: f64,
}

/// Seeded clustered vectors: 64 fixed cluster centres (from `centre_seed`) plus per-point noise
/// (from `noise_seed`). Data and queries share centres so queries are in-distribution; a query far
/// from all data is near-equidistant from everything in 384d, which makes recall meaningless.
fn clustered_vectors(n: usize, dim: usize, centre_seed: u64, noise_seed: u64) -> Vec<Vec<f32>> {
    fn rng(seed: u64) -> impl FnMut() -> f32 {
        let mut state = seed | 1;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f32 / (1u64 << 53) as f32 - 0.5
        }
    }
    let mut c = rng(centre_seed);
    let centres: Vec<Vec<f32>> = (0..64).map(|_| (0..dim).map(|_| c()).collect()).collect();
    let mut noise = rng(noise_seed);
    (0..n)
        .map(|i| centres[i % 64].iter().map(|x| x + 0.15 * noise()).collect())
        .collect()
}

fn run_approx_bench(dim: usize) -> Result<Vec<ApproxRow>, Box<dyn std::error::Error>> {
    let mut rows = Vec::new();
    let queries = clustered_vectors(200, dim, 0x5eed, 0xfeed);
    for &n in &[10_000usize, 100_000] {
        let tmp = tempfile::tempdir()?;
        let db = Db::open(
            tmp.path(),
            DbOptions {
                num_shards: 4,
                fsync_policy: FsyncPolicy::Never,
                checkpoint_interval: 0,
                ..Default::default()
            },
        )?;
        let now = current_unix_ms();
        for (c, chunk) in clustered_vectors(n, dim, 0x5eed, 0xda7a)
            .chunks(1000)
            .enumerate()
        {
            let batch = chunk
                .iter()
                .enumerate()
                .map(|(o, v)| {
                    let mut d = BlockDraft::simple("ann", format!("a-{}", c * 1000 + o), now);
                    d.state_summary.reservoir_embedding = Some(v.clone());
                    d.state_summary.embedder_id = Some("e384".into());
                    d
                })
                .collect();
            db.put_blocks_batch(batch)?;
        }
        let exact: Vec<Vec<IndexHit>> = queries
            .iter()
            .map(|q| db.search_vectors("ann", "e384", q, Metric::Cosine, 10))
            .collect::<Result<_, _>>()?;
        let t_exact = Instant::now();
        for q in queries.iter().take(50) {
            db.search_vectors("ann", "e384", q, Metric::Cosine, 10)?;
        }
        let exact_qps = 50.0 / t_exact.elapsed().as_secs_f64().max(1e-9);

        let t_build = Instant::now();
        db.search_vectors_with(
            "ann",
            "e384",
            &queries[0],
            Metric::Cosine,
            10,
            SearchMode::Approx { ef: 64 },
        )?;
        let build_secs = t_build.elapsed().as_secs_f64();

        for &ef in &[16usize, 64, 256] {
            let mode = SearchMode::Approx { ef };
            let mut lat = Vec::with_capacity(queries.len());
            let mut found = 0usize;
            let t = Instant::now();
            for (q, truth) in queries.iter().zip(&exact) {
                let t0 = Instant::now();
                let got = db.search_vectors_with("ann", "e384", q, Metric::Cosine, 10, mode)?;
                lat.push(t0.elapsed().as_secs_f64() * 1000.0);
                found += got
                    .iter()
                    .filter(|h| truth.iter().any(|e| e.block_id == h.block_id))
                    .count();
            }
            let qps = queries.len() as f64 / t.elapsed().as_secs_f64().max(1e-9);
            lat.sort_by(|a, b| a.total_cmp(b));
            let row = ApproxRow {
                n,
                ef,
                build_secs,
                qps,
                p50: lat[lat.len() / 2],
                p99: lat[((lat.len() as f64 * 0.99) as usize).min(lat.len() - 1)],
                recall: found as f64 / (queries.len() as f64 * 10.0),
                exact_qps,
            };
            println!(
                "approx n={} ef={} build={:.2}s qps={:.1} p50={:.3}ms p99={:.3}ms recall@10={:.3} exact_qps={:.1}",
                row.n, row.ef, row.build_secs, row.qps, row.p50, row.p99, row.recall, row.exact_qps
            );
            rows.push(row);
        }
    }
    Ok(rows)
}

/// Grid + coordinate refinement least-squares fit of USL (sigma, kappa >= 0).
fn fit_usl(points: &[(f64, f64)]) -> (f64, f64) {
    let base_qps = points.first().map(|p| p.1).unwrap_or(1.0).max(1e-9);
    let obs: Vec<(f64, f64)> = points.iter().map(|&(n, q)| (n, q / base_qps)).collect();

    let mut best_sigma = 0.0f64;
    let mut best_kappa = 0.0f64;
    let mut best_sse = f64::INFINITY;

    for s_i in 0..=200 {
        let sigma = s_i as f64 * 0.005;
        for k_i in 0..=200 {
            let kappa = k_i as f64 * 0.0005;
            let sse: f64 = obs
                .iter()
                .map(|&(n, c_obs)| {
                    let pred = n / (1.0 + sigma * (n - 1.0) + kappa * n * (n - 1.0));
                    let err = pred - c_obs;
                    err * err
                })
                .sum();
            if sse < best_sse {
                best_sse = sse;
                best_sigma = sigma;
                best_kappa = kappa;
            }
        }
    }
    (best_sigma, best_kappa)
}

fn default_wdbx_home() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library/Application Support/wdbx")
}

#[derive(Debug, serde::Deserialize)]
struct SimpleDraft {
    collection: String,
    text: String,
    #[serde(default)]
    vector: Option<Vec<f32>>,
    #[serde(default)]
    embedder_id: Option<String>,
    #[serde(default)]
    created_at_utc_ms: Option<i64>,
    #[serde(default)]
    encrypted: bool,
}

impl SimpleDraft {
    fn into_draft(self, now_ms: i64) -> BlockDraft {
        let mut d = BlockDraft::simple(
            self.collection,
            self.text,
            self.created_at_utc_ms.unwrap_or(now_ms),
        );
        if self.vector.is_some() {
            d.state_summary.embedder_id =
                Some(self.embedder_id.unwrap_or_else(|| "default".into()));
        }
        d.state_summary.reservoir_embedding = self.vector;
        if self.encrypted {
            d.retention = wdbx::RetentionClass::Encrypted;
        }
        d
    }
}

/// Opens the store at `dir`. A replica's directory opens read-only, so the inspection commands
/// work on it and the commands that write report that writes go to the leader.
fn open_store(dir: &std::path::Path) -> wdbx::Result<Db> {
    match wdbx::replica::ReplicaConfig::load(dir)? {
        Some(pin) => Db::open_replica(dir, DbOptions::default(), pin.leader_pubkey),
        None => Db::open(dir, DbOptions::default()),
    }
}

/// Opens the store at `dir` for a command that reads or changes existing data. Unlike
/// [`open_store`] it never creates a store, so a mistyped `--data-dir` is an error rather than an
/// empty result.
fn open_existing_store(dir: &std::path::Path) -> Result<Db, Box<dyn std::error::Error>> {
    // Every store has its WAL directory and its signing-key registry from the first open.
    if !dir.join("wal").is_dir() || !dir.join("keys.cbor").is_file() {
        return Err(format!(
            "no WDBX store at {} (expected wal/ and keys.cbor)",
            dir.display()
        )
        .into());
    }
    Ok(open_store(dir)?)
}

/// One search hit as JSON. The text of a sealed block is never printed.
fn hit_json(db: &Db, hit: &IndexHit) -> serde_json::Value {
    let block = db.get(&hit.block_id);
    let sealed = block
        .as_ref()
        .is_some_and(|b| b.retention == wdbx::RetentionClass::Encrypted);
    let text = block.as_ref().filter(|_| !sealed).map(|b| b.text.as_str());
    serde_json::json!({
        "block_id": hex::encode(hit.block_id),
        "score": hit.score,
        "seq": block.as_ref().map(|b| b.seq),
        "sealed": sealed,
        "text": text,
    })
}

/// Holds an exclusive lock on `<allowlist>.lock` while a command reads, changes and rewrites the
/// allowlist, so concurrent `token authorize`/`revoke` calls neither lose each other's changes nor
/// collide on the shared temp file. Blocks until any other holder finishes.
fn lock_allowlist(path: &std::path::Path) -> Result<fs::File, Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_file_name(name))?;
    lock.lock()?;
    Ok(lock)
}

fn run_token(cmd: TokenCmd, dir: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use wdbx::auth::{AuthorizedKeys, ClientKey};
    let default_keys = || dir.join("authorized_keys.cbor");
    match cmd {
        TokenCmd::Keygen { out } => {
            if out.exists() {
                return Err(format!(
                    "{} already exists; refusing to overwrite a key",
                    out.display()
                )
                .into());
            }
            let key = ClientKey::generate();
            key.save(&out)?;
            println!(
                "{}",
                serde_json::json!({
                    "key_id": key.key_id(),
                    "public_key": hex::encode(key.public_key()),
                    "path": out.display().to_string(),
                })
            );
        }
        TokenCmd::Authorize {
            pubkey,
            label,
            keys,
        } => {
            let path = keys.unwrap_or_else(default_keys);
            let bytes = hex::decode(pubkey.trim())?;
            let pk: [u8; 32] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| "public key must be 32 bytes of hex")?;
            let _guard = lock_allowlist(&path)?;
            let mut ak = AuthorizedKeys::load(&path)?;
            let key_id = ak.authorize(pk, label);
            ak.save(&path)?;
            println!(
                "{}",
                serde_json::json!({ "authorized": key_id, "keys": path.display().to_string() })
            );
        }
        TokenCmd::Revoke { key_id, keys } => {
            let path = keys.unwrap_or_else(default_keys);
            let _guard = lock_allowlist(&path)?;
            let mut ak = AuthorizedKeys::load(&path)?;
            let removed = ak.revoke(&key_id);
            if removed {
                ak.save(&path)?;
            }
            println!(
                "{}",
                serde_json::json!({ "revoked": key_id, "was_present": removed })
            );
            if !removed {
                std::process::exit(3);
            }
        }
        TokenCmd::List { keys } => {
            let ak = AuthorizedKeys::load(&keys.unwrap_or_else(default_keys))?;
            let list: Vec<_> = ak
                .keys
                .values()
                .map(|k| serde_json::json!({ "key_id": k.key_id, "public_key": hex::encode(k.public_key), "label": k.label }))
                .collect();
            println!("{}", serde_json::Value::Array(list));
        }
    }
    Ok(())
}
