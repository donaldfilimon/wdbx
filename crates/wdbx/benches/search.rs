use criterion::{Criterion, criterion_group, criterion_main};
use wdbx::{BlockDraft, Db, DbOptions, FsyncPolicy, Metric, current_unix_ms};

fn bench_search(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(
        tmp.path(),
        DbOptions {
            num_shards: 4,
            fsync_policy: FsyncPolicy::Never,
            checkpoint_interval: 0,
            ..Default::default()
        },
    )
    .unwrap();

    let dim = 384usize;
    let now = current_unix_ms();
    let mut batch = Vec::with_capacity(1000);
    for i in 0..10_000usize {
        let mut v = vec![0.0f32; dim];
        for (d, slot) in v.iter_mut().enumerate() {
            *slot = (((i * 73 + d * 19) % 1000) as f32 / 1000.0) - 0.5;
        }
        let mut draft = BlockDraft::simple("bench", format!("b-{i}"), now);
        draft.state_summary.reservoir_embedding = Some(v);
        draft.state_summary.embedder_id = Some("crit".into());
        batch.push(draft);
        if batch.len() == 1000 {
            db.put_blocks_batch(std::mem::take(&mut batch)).unwrap();
        }
    }
    if !batch.is_empty() {
        db.put_blocks_batch(batch).unwrap();
    }

    let query: Vec<f32> = (0..dim).map(|d| (d as f32 / dim as f32) - 0.5).collect();
    c.bench_function("wdbx_cosine_top10_10k_384d_4shards", |b| {
        b.iter(|| {
            db.search_vectors("bench", "crit", &query, Metric::Cosine, 10)
                .unwrap()
        })
    });
}

criterion_group!(benches, bench_search);
criterion_main!(benches);
