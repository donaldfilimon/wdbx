//! Scope and recovery at the public host API. Every directory is disposable.
use specimen_core::{
    canonical::{CanonicalAdapter, CanonicalConfig, CanonicalOperation, OperationKind},
    persistence::Store,
    personal::{MemoryOwner, PersonalMemory},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

static READY: AtomicBool = AtomicBool::new(false);
fn owner(tenant: u64, user: u64) -> MemoryOwner {
    MemoryOwner::from_host(tenant, user).unwrap()
}
fn directory(root: &Path) -> PathBuf {
    fs::read_dir(root).unwrap().next().unwrap().unwrap().path()
}
fn blob(root: &Path) -> PathBuf {
    directory(&directory(root).join("assets"))
}

#[test]
fn scope_checks_precede_search_dispatch_and_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let me = owner(1, 2);
    let mut memory = PersonalMemory::open(temp.path(), me).unwrap();
    let id = memory
        .remember(
            me,
            memory.revision(me).unwrap(),
            "display units",
            "metric",
            &READY,
        )
        .unwrap();
    let job = memory.prepare_search(me, "Metric display", 10).unwrap();
    for other in [owner(1, 3), owner(4, 2)] {
        let mut separate = PersonalMemory::open(temp.path(), other).unwrap();
        separate
            .remember(
                other,
                separate.revision(other).unwrap(),
                "display units",
                "imperial",
                &READY,
            )
            .unwrap();
        assert_eq!(
            memory.search(other, "metric", 10).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(
            memory.prepare_search(other, "", 0).err().unwrap().code,
            "WrongScope"
        );
        assert_eq!(
            separate.run_search(other, &job).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(
            separate.cancel_search(other, &job).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(
            memory.cancel_search(other, &job).unwrap_err().code,
            "WrongScope"
        );
        assert!(separate.search(other, "metric", 10).unwrap().is_empty());
        assert_eq!(
            separate.search(other, "display", 10).unwrap()[0].value,
            "imperial"
        );
    }
    let hits = memory.run_search(me, &job).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, id);
    assert_eq!(memory.run_search(me, &job).unwrap_err().code, "SpentJob");
}

#[test]
fn corrections_and_forgets_replace_every_active_index_and_invalidate_old_jobs() {
    let temp = tempfile::tempdir().unwrap();
    let me = owner(5, 6);
    let mut memory = PersonalMemory::open(temp.path(), me).unwrap();
    let id = memory
        .remember(
            me,
            memory.revision(me).unwrap(),
            "height units",
            "metric",
            &READY,
        )
        .unwrap();
    let previous = memory.prepare_search(me, "metric", 1).unwrap();
    memory
        .correct(me, memory.revision(me).unwrap(), &id, "imperial", &READY)
        .unwrap();
    assert_eq!(
        memory.run_search(me, &previous).unwrap_err().code,
        "StaleJob"
    );
    assert!(memory.search(me, "metric", 1).unwrap().is_empty());
    assert_eq!(memory.search(me, "height imperial", 1).unwrap()[0].id, id);
    let before_rebuild = memory.prepare_search(me, "imperial", 1).unwrap();
    memory.rebuild(me, &READY).unwrap();
    assert_eq!(
        memory.run_search(me, &before_rebuild).unwrap_err().code,
        "StaleJob"
    );
    let before_forget = memory.prepare_search(me, "imperial", 1).unwrap();
    memory
        .forget(me, memory.revision(me).unwrap(), &id, &READY)
        .unwrap();
    assert_eq!(
        memory.run_search(me, &before_forget).unwrap_err().code,
        "StaleJob"
    );
    assert!(memory.search(me, "imperial", 1).unwrap().is_empty());
    let interrupted = memory.prepare_search(me, "imperial", 1).unwrap();
    drop(memory);
    let reopened = PersonalMemory::open(temp.path(), me).unwrap();
    assert_eq!(
        reopened.run_search(me, &interrupted).unwrap_err().code,
        "StaleJob"
    );
    assert!(reopened.lookup(me, "height units").unwrap().is_none());
    assert!(reopened.search(me, "imperial", 1).unwrap().is_empty());
}

#[test]
fn bounded_all_term_search_keeps_order_and_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let me = owner(1, 1);
    let mut memory = PersonalMemory::open(temp.path(), me).unwrap();
    for (key, value) in [
        ("zulu", "café menu"),
        ("beta", "café menu"),
        ("alpha", "menu"),
    ] {
        memory
            .remember(me, memory.revision(me).unwrap(), key, value, &READY)
            .unwrap();
    }
    for (q, n) in [("", 1), ("...", 1), ("menu", 0), ("menu", 101)] {
        assert!(memory.search(me, q, n).is_err());
    }
    let q = "CAFÉ, menu café";
    let cancelled = memory.prepare_search(me, q, 2).unwrap();
    memory.cancel_search(me, &cancelled).unwrap();
    assert_eq!(
        memory.run_search(me, &cancelled).unwrap_err().code,
        "Cancelled"
    );
    let results = memory.search(me, q, 100).unwrap();
    assert_eq!(
        results.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(),
        ["beta", "zulu"]
    );
    assert_eq!(memory.search(me, q, 1).unwrap()[0].key, "beta");
    assert!(memory.search(me, "alpha café", 1).unwrap().is_empty());
}

#[test]
fn swapping_a_foreign_blob_disables_lookup_and_search_until_reconciled() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let alice = owner(5, 1);
    let bob = owner(5, 2);
    let mut first = PersonalMemory::open(a.path(), alice).unwrap();
    let mut second = PersonalMemory::open(b.path(), bob).unwrap();
    let id = first
        .remember(
            alice,
            first.revision(alice).unwrap(),
            "theme",
            "night",
            &READY,
        )
        .unwrap();
    second
        .remember(bob, second.revision(bob).unwrap(), "theme", "day", &READY)
        .unwrap();
    let original = blob(a.path());
    let other = blob(b.path());
    let saved = fs::read(&original).unwrap();
    let queued = first.prepare_search(alice, "theme", 1).unwrap();
    fs::write(&original, fs::read(&other).unwrap()).unwrap();
    assert_eq!(
        first.rebuild(alice, &READY).unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(
        first.lookup(alice, "theme").unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(first.read(alice, &id).unwrap_err().code, "ProjectionGap");
    assert_eq!(
        first.search(alice, "day", 1).unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(
        first.run_search(alice, &queued).unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(second.search(bob, "theme", 1).unwrap()[0].value, "day");
    drop(first);
    assert!(matches!(PersonalMemory::open(a.path(),alice), Err(e) if e.code=="ProjectionGap"));
    fs::write(original, saved).unwrap();
    let restored = PersonalMemory::open(a.path(), alice).unwrap();
    assert_eq!(
        restored.search(alice, "theme", 1).unwrap()[0].value,
        "night"
    );
    assert!(restored.search(alice, "day", 1).unwrap().is_empty());
    assert_eq!(
        restored.run_search(alice, &queued).unwrap_err().code,
        "StaleJob"
    );
}

#[test]
fn reopen_after_ledger_append_before_journal_commit_never_serves_a_stale_view() {
    let root = tempfile::tempdir().unwrap();
    let me = owner(8, 1);
    let mut memory = PersonalMemory::open(root.path(), me).unwrap();
    memory
        .remember(me, memory.revision(me).unwrap(), "units", "metric", &READY)
        .unwrap();
    drop(memory);
    let path = directory(root.path());
    let snapshot = Store::open_read_only(&path).unwrap();
    let mut specimen = snapshot.snapshot.specimen.clone();
    let scope = specimen["personalScope"].as_str().unwrap().to_owned();
    let supersedes = Some(*snapshot.journal().last_edit().unwrap().episode.as_bytes());
    drop(snapshot);
    specimen["nodes"][0]["entries"][0]["alternatives"][0]["action"] = serde_json::json!("imperial");
    let config = CanonicalConfig {
        scope,
        ..Default::default()
    };
    let mut adapter = CanonicalAdapter::open_in(&path, config.clone()).unwrap();
    let change = CanonicalOperation::new(
        "interrupted_correction",
        OperationKind::Edit {
            specimen,
            supersedes,
        },
    )
    .unwrap();
    assert!(adapter.commit(&change).receipt().is_some());
    // Deterministic cut point after durable append, before the document,
    // content blob and journal could be published by the Studio writer.
    drop(adapter);
    assert!(matches!(PersonalMemory::open(root.path(),me), Err(e) if e.code=="ProjectionGap"));
    let adapter = CanonicalAdapter::open_in(&path, config).unwrap();
    assert_eq!(adapter.full_projection().unwrap().episodes.len(), 2);
    let other = owner(8, 2);
    assert!(
        PersonalMemory::open(root.path(), other)
            .unwrap()
            .search(other, "units", 1)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn deleting_and_recreating_an_identical_key_and_value_never_reuses_work_or_identity() {
    let root = tempfile::tempdir().unwrap();
    let me = owner(1, 7);
    let mut memory = PersonalMemory::open(root.path(), me).unwrap();
    let old = memory
        .remember(
            me,
            memory.revision(me).unwrap(),
            "home units",
            "metric",
            &READY,
        )
        .unwrap();
    let old_revision = memory.revision(me).unwrap();
    let old_search = memory.prepare_search(me, "metric", 1).unwrap();
    memory.forget(me, old_revision, &old, &READY).unwrap();
    let removed_revision = memory.revision(me).unwrap();
    let while_absent = memory.prepare_search(me, "metric", 1).unwrap();
    let new = memory
        .remember(me, removed_revision, "home units", "metric", &READY)
        .unwrap();
    assert_ne!(old, new);
    let current = memory.revision(me).unwrap();
    for ticket in [&old_search, &while_absent] {
        assert_eq!(memory.run_search(me, ticket).unwrap_err().code, "StaleJob");
        assert_eq!(
            memory.cancel_search(me, ticket).unwrap_err().code,
            "StaleJob"
        );
    }
    for revision in [old_revision, removed_revision] {
        assert_eq!(
            memory.forget(me, revision, &new, &READY).unwrap_err().code,
            "Conflict"
        );
    }
    assert_eq!(
        memory.forget(me, current, &old, &READY).unwrap_err().code,
        "Missing"
    );
    assert_eq!(memory.search(me, "metric", 1).unwrap()[0].id, new);
    drop(memory);
    let reopened = PersonalMemory::open(root.path(), me).unwrap();
    assert!(reopened.read(me, &old).unwrap().is_none());
    assert_eq!(reopened.lookup(me, "home units").unwrap().unwrap().id, new);
    assert_eq!(reopened.search(me, "metric", 1).unwrap()[0].id, new);
}

#[test]
fn zero_revision_same_owner_in_different_roots_does_not_admit_foreign_work() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let me = owner(8, 5);
    let first = PersonalMemory::open(a.path(), me).unwrap();
    let second = PersonalMemory::open(b.path(), me).unwrap();
    let ticket = first.prepare_search(me, "units", 1).unwrap();
    assert_eq!(first.revision(me).unwrap(), second.revision(me).unwrap());
    assert_eq!(second.run_search(me, &ticket).unwrap_err().code, "StaleJob");
    assert_eq!(
        second.cancel_search(me, &ticket).unwrap_err().code,
        "StaleJob"
    );
    assert!(first.run_search(me, &ticket).unwrap().is_empty());
}
