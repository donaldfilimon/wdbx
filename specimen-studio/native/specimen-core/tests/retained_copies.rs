//! C15 local observation only. No external roots, real user records or physical erasure.
//! Fixture writers and any host reopen are outside the read-only interval.
use abi_wdbx::{
    DurableStore, RecordId, StorePaths, VersionedSnapshot, VersionedStore,
    open_versioned_read_only, read_v2_root,
    v2::{MigrationStatus, ObjectSecurity, migration_status},
};
use serde_json::{Value, json};
use specimen_core::{
    canonical::{JOURNAL_KEY, Journal, LEDGER_DIRECTORY},
    persistence::{Snapshot, Store},
    personal::{MemoryOwner, PersonalMemory},
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, ErrorKind},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::{TempDir, tempdir};

static READY: AtomicBool = AtomicBool::new(false);

// Only walk our own tiny closed fixture. Include empty directories and reject
// links. Compare actual bytes without rendering any of them on failure.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            let contents = if kind.is_dir() {
                pending.push(path.clone());
                None
            } else {
                assert!(kind.is_file());
                Some(fs::read(&path).unwrap())
            };
            entries.insert(path.strip_prefix(root).unwrap().to_owned(), contents);
        }
    }
    entries
}

fn unchanged<T>(fixture: &TempDir, observe: impl FnOnce() -> T) -> T {
    let before = tree(fixture.path());
    assert!(!before.is_empty());
    let report = observe();
    assert!(before == tree(fixture.path()), "inventory mutated storage");
    report
}

fn only_child(dir: &Path) -> PathBuf {
    let mut entries = fs::read_dir(dir).unwrap();
    let child = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none());
    child
}

fn document(root: &Path) -> (Snapshot, Option<Journal>, Vec<Snapshot>) {
    let store = read_v2_root(&root.join("store"), &ObjectSecurity::plaintext()).unwrap();
    let raw = store.preferred_value("studio/snapshot").unwrap();
    let snapshot: Snapshot = serde_json::from_str(raw).unwrap();
    snapshot.validate().unwrap();
    let journal = store
        .preferred_value(JOURNAL_KEY)
        .map(|s| serde_json::from_str(s).unwrap());
    let mut history: Vec<Snapshot> = store
        .kv_versions("studio/snapshot")
        .unwrap()
        .iter()
        .map(|v| serde_json::from_str(&v.value).unwrap())
        .collect();
    history.sort_by_key(|s| s.revision);
    (snapshot, journal, history)
}

#[derive(PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum CopyState {
    Retained,
    Inconsistent,
    Unknown,
}

fn observe_export(path: &Path, expected: &Snapshot) -> CopyState {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return CopyState::Unknown,
        Err(e) => panic!("archive read failed: {:?}", e.kind()),
    };
    let actual = zip::ZipArchive::new(Cursor::new(bytes))
        .ok()
        .and_then(|mut zip| {
            zip.validate_header_consistency().ok()?;
            // A text-only fixture produces a single manifest, with no attachments.
            if zip.len() != 1 {
                return None;
            }
            serde_json::from_reader::<_, Snapshot>(zip.by_name("manifest.json").ok()?).ok()
        });
    if actual.is_some_and(|s| {
        s.validate().is_ok()
            && serde_json::to_value(s).unwrap() == serde_json::to_value(expected).unwrap()
    }) {
        CopyState::Retained
    } else {
        CopyState::Inconsistent
    }
}

#[test]
fn logical_forget_and_retained_copies_are_independent_observations() {
    let fixture = tempdir().unwrap();
    let profiles = fixture.path().join("profiles");
    let me = MemoryOwner::from_host(5, 6).unwrap();
    let other = MemoryOwner::from_host(5, 7).unwrap();
    let mut memory = PersonalMemory::open(&profiles, me).unwrap();
    let profile = only_child(&profiles);
    let survivor = memory
        .remember(me, memory.revision(me).unwrap(), "theme", "day", &READY)
        .unwrap();
    let id = memory
        .remember(
            me,
            memory.revision(me).unwrap(),
            "height units",
            "metric",
            &READY,
        )
        .unwrap();
    let old_job = memory.prepare_search(me, "metric", 1).unwrap();
    memory
        .correct(me, memory.revision(me).unwrap(), &id, "imperial", &READY)
        .unwrap();
    assert_eq!(
        memory.run_search(me, &old_job).unwrap_err().code,
        "StaleJob"
    );
    assert!(memory.search(me, "metric", 1).unwrap().is_empty());
    assert_eq!(memory.search(me, "imperial", 1).unwrap()[0].id, id);
    assert_eq!(memory.read(other, &id).unwrap_err().code, "WrongScope");
    drop(memory);

    // The synthetic host archives revision three while it is still current.
    // This detached workspace is never admitted as the owner's current profile.
    let export = fixture.path().join("export.wdbxspecimen");
    let detached = fixture.path().join("detached");
    let incomplete = fixture.path().join("incomplete.wdbxspecimen");
    let host = Store::open(&profile).unwrap();
    assert_eq!(host.snapshot.revision, 3);
    host.export(&export).unwrap();
    drop(host);
    Store::open(&detached).unwrap().import(&export, 0).unwrap();
    fs::write(&incomplete, b"PK").unwrap();
    let mut memory = PersonalMemory::open(&profiles, me).unwrap();
    let pending = memory.prepare_search(me, "imperial", 1).unwrap();
    memory
        .forget(me, memory.revision(me).unwrap(), &id, &READY)
        .unwrap();
    assert_eq!(
        memory.run_search(me, &pending).unwrap_err().code,
        "StaleJob"
    );
    let interrupted = memory.prepare_search(me, "imperial", 1).unwrap();
    drop(memory);
    let mut independent = PersonalMemory::open(&profiles, other).unwrap();
    let foreign = independent
        .remember(
            other,
            independent.revision(other).unwrap(),
            "height units",
            "metric",
            &READY,
        )
        .unwrap();
    drop(independent);

    // No Studio open (even open_read_only takes a v2 lease), repair, import,
    // cleanup, or ledger replay with a writer anywhere in this interval.
    let report = unchanged(&fixture, || {
        let (live, journal, history) = document(&profile);
        assert_eq!(live.revision, 4);
        assert!(live.specimen["personalScope"] == profile.file_name().unwrap().to_str().unwrap());
        assert_eq!(live.native_ids.len(), 1);
        let journal = journal.unwrap();
        let edits: Vec<_> = journal.edits().collect();
        let forgets: Vec<_> = journal.forgets().collect();
        assert_eq!((edits.len(), forgets.len()), (4, 1));
        let corrected = edits[2];
        let forgotten = forgets[0];
        assert!(corrected.supersedes == Some(edits[1].episode));
        assert!(forgotten.forgets == Some(corrected.episode));
        let documents: Vec<Value> = edits
            .iter()
            .map(|entry| {
                let key = entry.content.unwrap().to_hex();
                let bytes = fs::read(profile.join("assets").join(&key)).unwrap();
                assert!(specimen_core::digest(&bytes) == key);
                serde_json::from_slice(&bytes).unwrap()
            })
            .collect();
        assert_eq!(fs::read_dir(profile.join("assets")).unwrap().count(), 4);
        assert_eq!(history.len(), documents.len());
        for (index, record) in history.iter().enumerate() {
            assert_eq!(record.revision, index as u64 + 1);
            assert!(record.specimen == documents[index]);
        }
        assert!(documents[3] == live.specimen);
        assert!(documents[0]["nodes"] == live.specimen["nodes"]);
        let original = &documents[1]["nodes"][1];
        let revised = &documents[2]["nodes"][1];
        assert!(original["ref"].is_string() && original["ref"] == revised["ref"]);
        assert!(original["entries"][0]["alternatives"][0]["action"] == "metric");
        assert!(revised["entries"][0]["alternatives"][0]["action"] == "imperial");
        let entry_id = revised["entries"][0]["id"].as_str().unwrap();
        assert!(!live.native_ids.contains_key(entry_id));
        assert_eq!((forgotten.erases.len(), live.tombstones.len()), (1, 1));
        assert!(forgotten.erases[0].node == *revised);
        assert!(forgotten.erases[0].to_value() == live.tombstones[0]);
        let ledger =
            fs::read_to_string(profile.join(LEDGER_DIRECTORY).join("episodes.v1.jsonl")).unwrap();
        assert_eq!(ledger.lines().count(), journal.entries.len());
        assert!(!ledger.contains("metric") && !ledger.contains("imperial"));
        let (copy, _, _) = document(&detached);
        assert!(copy.specimen == documents[2] && copy.native_ids.contains_key(entry_id));
        let recovery = only_child(&detached.join("recovery"));
        assert!(fs::read(&recovery).unwrap() == fs::read(&export).unwrap());
        let archived = observe_export(&export, &history[2]);
        let recovered = observe_export(&recovery, &history[2]);
        let stale = observe_export(&export, &live);
        let truncated = observe_export(&incomplete, &history[2]);
        let missing = fixture.path().join("unobserved");
        let unavailable = observe_export(&missing, &history[2]);
        assert_eq!(archived, CopyState::Retained);
        assert_eq!(recovered, CopyState::Retained);
        assert_eq!(stale, CopyState::Inconsistent);
        assert_eq!(truncated, CopyState::Inconsistent);
        assert_eq!(unavailable, CopyState::Unknown);
        assert!(read_v2_root(&missing, &ObjectSecurity::plaintext()).is_err());
        json!({
            "owner": "studio", "prior": edits[1].sequence, "corrected": corrected.sequence,
            "current": edits[3].sequence, "forget": forgotten.sequence,
            "blobs": documents.len(), "versions": history.len(),
            "snapshot_tombstones": live.tombstones.len(), "journal_rows": forgotten.erases.len(),
            "active_ids": live.native_ids.len(), "detached_ids": copy.native_ids.len(),
            "archive": archived, "import_recovery": recovered, "as_current": stale,
            "incomplete": truncated, "unavailable": unavailable
        })
    });

    let reopened = PersonalMemory::open(&profiles, me).unwrap();
    assert!(reopened.read(me, &id).unwrap().is_none());
    assert!(reopened.lookup(me, "height units").unwrap().is_none());
    for word in ["metric", "imperial"] {
        assert!(reopened.search(me, word, 1).unwrap().is_empty());
    }
    assert_eq!(reopened.search(me, "day", 1).unwrap()[0].id, survivor);
    assert_eq!(
        reopened.run_search(me, &interrupted).unwrap_err().code,
        "StaleJob"
    );
    assert_eq!(reopened.read(me, &foreign).unwrap_err().code, "WrongScope");
    let second = PersonalMemory::open(&profiles, other).unwrap();
    assert_eq!(second.search(other, "metric", 1).unwrap()[0].id, foreign);
    println!("c15-local-v1 {report}");
}

#[test]
fn migrated_store_retains_a_checkpoint_and_older_segment_despite_current_projection() {
    // This is the versioned consumer store, not a backup produced by Studio.
    let fixture = tempdir().unwrap();
    let paths = StorePaths::new(fixture.path().join("consumer"));
    let mut old = DurableStore::open(paths.clone()).unwrap();
    old.put("units", "metric").unwrap();
    let original_id = RecordId::from(old.put_vector(&[1.0, 0.0]).unwrap());
    old.checkpoint().unwrap();
    drop(old);
    let mut source = tree(&paths.dir);
    source.retain(|name, _| !name.to_string_lossy().ends_with(".writer.lock"));
    assert!(!source.is_empty());

    let mut store = VersionedStore::open(paths.clone()).unwrap();
    assert!(store.migration_report().migrated);
    let earlier = store.compact().unwrap();
    let earlier_bytes = fs::read(&earlier.path).unwrap();
    assert!(!earlier_bytes.is_empty());
    store.put("units", "imperial").unwrap();
    let survivor = store.put_vector(&[0.8, 0.2]).unwrap();
    let latest = store.compact().unwrap();
    drop(store);

    let report = unchanged(&fixture, || {
        let MigrationStatus::V2 {
            generation,
            backup: Some(backup),
            ..
        } = migration_status(&paths).unwrap()
        else {
            panic!("missing migration receipt")
        };
        assert!(generation.parent() == Some(paths.dir.as_path()));
        assert!(backup.parent() == Some(paths.dir.as_path()));
        let backed_up = tree(&backup);
        assert!(backed_up == source, "checkpoint backup changed");
        for (name, bytes) in &source {
            assert!(fs::read(paths.dir.join(name)).unwrap() == *bytes.as_ref().unwrap());
        }
        let legacy = open_versioned_read_only(&StorePaths::new(backup)).unwrap();
        assert_eq!(legacy.format_version(), 1);
        assert!(legacy.preferred_value("units") == Some("metric"));
        assert_eq!(legacy.vector_ids(), [original_id]);

        let current = open_versioned_read_only(&paths).unwrap();
        let VersionedSnapshot::V2(view) = &current else {
            panic!("expected active generation")
        };
        assert!(current.preferred_value("units") == Some("imperial"));
        let retained = view.kv_versions("units").unwrap();
        assert_eq!(retained.len(), 2);
        assert!(retained.iter().any(|v| v.value == "metric"));
        let segments = generation.join("segments");
        assert!(
            earlier.path.parent() == Some(&segments) && latest.path.parent() == Some(&segments)
        );
        assert!(latest.path != earlier.path && latest.path.is_file());
        assert!(fs::read(&earlier.path).unwrap() == earlier_bytes);
        assert!(latest.covered_heads == *view.heads());
        let count = |name: &str| fs::read_dir(generation.join(name)).unwrap().count();
        let (journals, heads) = (count("journals"), count("heads"));
        assert!(journals > 0 && heads > 0);
        // Filtering changes the derived search view. The backing vector remains.
        let hits = current
            .search_eligible(&[1.0, 0.0], 1, |id| id == survivor)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, survivor);
        assert!(current.vector_ids().contains(&original_id));
        assert_eq!(current.search(&[1.0, 0.0], 1).unwrap()[0].id, original_id);
        json!({
            "owner": "versioned", "checkpoint_files": source.len(), "backup_files": backed_up.len(),
            "segments": count("segments"), "journals": journals, "heads": heads,
            "retained_versions": retained.len(), "eligible_hits": hits.len(),
            "stored_vectors": current.vector_ids().len()
        })
    });
    println!("c15-local-v1 {report}");
}
