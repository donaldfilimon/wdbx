//! Public retrieval contracts on isolated synthetic v1 and v2 records.

use abi_wdbx::{
    HnswError, RecordId, Snapshot, StorePaths, V2Mutation, V2Snapshot, VersionedError,
    VersionedSearchResult, VersionedSnapshot, VersionedStore,
};
use std::cell::Cell;
use std::sync::Arc;
use uuid::Uuid;

const QUERY: &[f32] = &[1.0, 0.0];

struct Scratch(StorePaths);

impl Scratch {
    fn new() -> Self {
        Self(StorePaths::new(abi_foundation::temp_path::temp_file_path(
            "wdbx-eligible",
            "store",
        )))
    }

    fn open(&self) -> VersionedStore {
        VersionedStore::open(self.0.clone()).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0.dir);
    }
}

fn put(id: RecordId, values: &[f32]) -> V2Mutation {
    V2Mutation::PutVector {
        id,
        values: values.to_vec(),
    }
}

#[test]
fn closer_excluded_records_cannot_consume_the_result_budget() {
    let paths = Scratch::new();
    let mut store = paths.open();
    let mut legacy = Snapshot::new();
    let mut mutations = Vec::new();
    for i in 1..=101_u16 {
        let id = u64::from(i);
        let vector = vec![1.0, f32::from(i) / 1000.0];
        mutations.push(put(RecordId::Legacy(id), &vector));
        legacy.vectors.insert(id, vector);
    }
    let allowed = RecordId::V2(Uuid::from_u128(102));
    mutations.push(put(allowed, &[0.0, 1.0]));
    legacy.vectors.insert(102, vec![0.0, 1.0]);
    store.commit_export(mutations).unwrap();

    for (snapshot, target) in [
        (
            VersionedSnapshot::V1(Arc::new(legacy)),
            RecordId::Legacy(102),
        ),
        (VersionedSnapshot::V2(store.snapshot()), allowed),
    ] {
        // Filtering the old top 100 after retrieval loses the only eligible row.
        let unfiltered = snapshot.search(QUERY, 100).unwrap();
        assert_eq!(unfiltered.len(), 100);
        assert!(unfiltered.iter().all(|hit| hit.id != target));
        for limit in [1, 100] {
            let hits = snapshot
                .search_eligible(QUERY, limit, |id| id == target)
                .unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, target);
            assert_eq!(hits[0].vector(), [0.0, 1.0]);
        }
    }
    let hits = store.search_eligible(QUERY, 1, |id| id == allowed).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, allowed);
}

fn ranking(hits: &[VersionedSearchResult]) -> Vec<(RecordId, u32)> {
    hits.iter()
        .map(|hit| (hit.id, hit.score.to_bits()))
        .collect()
}

#[test]
fn all_none_ties_and_limits_use_public_ids_and_preserve_width_checks() {
    let paths = Scratch::new();
    let mut store = paths.open();
    let first = RecordId::Legacy(2);
    let second = RecordId::V2(Uuid::from_u128(2));
    let third = RecordId::V2(Uuid::from_u128(9));
    store
        .commit_export(vec![
            put(third, QUERY),
            put(second, QUERY),
            put(first, QUERY),
        ])
        .unwrap();
    let mut legacy = Snapshot::new();
    for id in [9, 4, 2] {
        legacy.vectors.insert(id, QUERY.to_vec());
    }
    for (snapshot, expected) in [
        (
            VersionedSnapshot::V1(Arc::new(legacy)),
            [first, RecordId::Legacy(4), RecordId::Legacy(9)],
        ),
        (
            VersionedSnapshot::V2(store.snapshot()),
            [first, second, third],
        ),
    ] {
        let all = snapshot.search_eligible(QUERY, 10, |_| true).unwrap();
        let expected_ranking = expected.map(|id| (id, 1.0_f32.to_bits()));
        assert_eq!(ranking(&all), expected_ranking);
        assert_eq!(
            ranking(&snapshot.search(QUERY, 10).unwrap()),
            expected_ranking
        );
        assert!(
            snapshot
                .search_eligible(QUERY, 10, |_| false)
                .unwrap()
                .is_empty()
        );
        for limit in 0..=2 {
            let subset = snapshot
                .search_eligible(QUERY, limit, |id| id != first)
                .unwrap();
            assert_eq!(ranking(&subset), &expected_ranking[1..=limit]);
        }
        for limit in [0, 1] {
            assert!(matches!(
                snapshot.search_eligible(&[1.0], limit, |_| false),
                Err(VersionedError::Hnsw(HnswError::DimensionMismatch {
                    expected: 2,
                    found: 1
                }))
            ));
        }
    }
    assert!(
        store
            .search_eligible(QUERY, 1, |_| false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ranking(&store.search(QUERY, 2).unwrap()),
        ranking(&store.search_eligible(QUERY, 2, |_| true).unwrap())
    );
}

#[test]
fn empty_views_validate_queries_without_calling_the_predicate() {
    for snapshot in [
        VersionedSnapshot::Empty,
        VersionedSnapshot::V1(Arc::new(Snapshot::new())),
        VersionedSnapshot::V2(Arc::new(V2Snapshot::default())),
    ] {
        let unreachable = |_| panic!("empty snapshot has no record IDs");
        assert!(
            snapshot
                .search_eligible(QUERY, 3, unreachable)
                .unwrap()
                .is_empty()
        );
        for invalid in [&[][..], &[f32::NAN]] {
            assert!(matches!(
                snapshot.search_eligible(invalid, 0, unreachable),
                Err(VersionedError::Hnsw(HnswError::InvalidDimensions { .. }))
            ));
        }
    }
}

#[test]
fn preferred_vector_is_ranked_once_with_conflicts_and_old_views_intact() {
    let paths = Scratch::new();
    let peer_paths = Scratch::new();
    let mut store = paths.open();
    let mut peer = peer_paths.open();
    let id = RecordId::V2(Uuid::from_u128(71));
    store.commit_export(vec![put(id, QUERY)]).unwrap();
    let concurrent = peer.commit_export(vec![put(id, &[0.0, 1.0])]).unwrap();
    store.import_committed(&concurrent).unwrap();
    let before = store.get_vector(id).unwrap();
    assert_eq!(before.conflicts.len(), 1);
    let snapshot = VersionedSnapshot::V2(store.snapshot());
    let calls = Cell::new(0);
    let hits = store
        .search_eligible(QUERY, 3, |candidate| {
            calls.set(calls.get() + 1);
            candidate == id
        })
        .unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, id);
    assert_eq!(hits[0].vector(), before.preferred.value);
    assert!(
        store
            .search_eligible(QUERY, 3, |_| false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.get_vector(id).unwrap(), before);

    store.commit_export(vec![put(id, &[-1.0, 0.0])]).unwrap();
    assert_eq!(
        store.search_eligible(QUERY, 1, |row| row == id).unwrap()[0].vector(),
        [-1.0, 0.0]
    );
    assert_eq!(
        snapshot.search_eligible(QUERY, 1, |row| row == id).unwrap()[0].vector(),
        before.preferred.value
    );
    drop(snapshot);
    drop(store);
    assert_eq!(hits[0].vector(), before.preferred.value);
}

#[test]
fn ineligible_mixed_width_import_preserves_the_existing_index_error() {
    let paths = Scratch::new();
    let peer_paths = Scratch::new();
    let mut store = paths.open();
    let mut peer = peer_paths.open();
    let first = RecordId::Legacy(1);
    store.commit_export(vec![put(first, QUERY)]).unwrap();
    // Local writes require a fixed width. Imported historical records may differ.
    let other = peer
        .commit_export(vec![put(RecordId::Legacy(2), &[1.0])])
        .unwrap();
    store.import_committed(&other).unwrap();
    for result in [
        store.search(QUERY, 1),
        store.search_eligible(QUERY, 1, |id| id == first),
        store.search_eligible(QUERY, 1, |_| false),
    ] {
        assert!(matches!(
            result,
            Err(VersionedError::Hnsw(HnswError::DimensionMismatch {
                expected: 2,
                found: 1
            }))
        ));
    }
}
