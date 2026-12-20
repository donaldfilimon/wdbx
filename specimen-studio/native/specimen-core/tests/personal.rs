//! Host-supplied identities and disposable local profiles. The tests inspect
//! active reads and the rebuilt projection, never physical destruction.
use specimen_core::personal::{MemoryOwner, PersonalMemory};
use std::{fs, sync::atomic::AtomicBool};

static READY: AtomicBool = AtomicBool::new(false);
fn owner(tenant: u64, actor: u64) -> MemoryOwner {
    MemoryOwner::from_host(tenant, actor).unwrap()
}

#[test]
fn correction_forget_and_rebuild_never_replay_a_stale_revision() {
    let profile = tempfile::tempdir().unwrap();
    let me = owner(11, 21);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    let empty = memory.revision(me).unwrap();
    let id = memory
        .remember(me, empty, "display units", "imperial", &READY)
        .unwrap();
    let initial = memory.revision(me).unwrap();
    let other = memory
        .remember(me, initial, "language", "English", &READY)
        .unwrap();
    let before = memory.revision(me).unwrap();
    memory.correct(me, before, &id, "metric", &READY).unwrap();
    assert_eq!(
        memory.lookup(me, "display units").unwrap().unwrap().value,
        "metric"
    );
    assert_eq!(memory.read(me, &id).unwrap().unwrap().value, "metric");
    let updated = memory.revision(me).unwrap();
    assert_eq!(
        memory
            .correct(me, before, &id, "old", &READY)
            .unwrap_err()
            .code,
        "Conflict"
    );
    drop(memory);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    assert_eq!(memory.revision(me).unwrap(), updated);
    assert_eq!(memory.read(me, &id).unwrap().unwrap().value, "metric");
    memory.forget(me, updated, &id, &READY).unwrap();
    let after = memory.revision(me).unwrap();
    let report = memory.rebuild(me, &READY).unwrap();
    assert_eq!(report.active, 1);
    assert_eq!(report.logical_forgets, 1);
    assert_eq!(report.supersessions, 2);
    assert!(memory.lookup(me, "display units").unwrap().is_none());
    assert!(memory.read(me, &id).unwrap().is_none());
    drop(memory);

    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    assert_eq!(memory.revision(me).unwrap(), after);
    assert_eq!(
        memory
            .remember(me, empty, "display units", "imperial", &READY)
            .unwrap_err()
            .code,
        "Conflict"
    );
    assert_eq!(
        memory
            .correct(me, updated, &id, "stale", &READY)
            .unwrap_err()
            .code,
        "Conflict"
    );
    assert_eq!(
        memory
            .correct(me, after, &id, "stale", &READY)
            .unwrap_err()
            .code,
        "Missing"
    );
    assert!(memory.read(me, &id).unwrap().is_none());
    assert!(memory.lookup(me, "display units").unwrap().is_none());
    assert_eq!(memory.read(me, &other).unwrap().unwrap().value, "English");
    assert_eq!(memory.revision(me).unwrap(), after);
}

#[test]
fn independent_users_and_tenants_never_share_reads_handles_or_revisions() {
    let profile = tempfile::tempdir().unwrap();
    let a = owner(3, 4);
    let mut alice = PersonalMemory::open(profile.path(), a).unwrap();
    let id = alice
        .remember(a, alice.revision(a).unwrap(), "theme", "green", &READY)
        .unwrap();
    let rev = alice.revision(a).unwrap();
    for b in [owner(3, 5), owner(7, 4)] {
        let mut bob = PersonalMemory::open(profile.path(), b).unwrap();
        assert!(bob.lookup(b, "theme").unwrap().is_none());
        let own = bob
            .remember(b, bob.revision(b).unwrap(), "theme", "gold", &READY)
            .unwrap();
        let local = bob.revision(b).unwrap();
        assert_eq!(bob.lookup(a, "theme").unwrap_err().code, "WrongScope");
        assert_eq!(alice.read(b, &id).unwrap_err().code, "WrongScope");
        assert_eq!(bob.read(b, &id).unwrap_err().code, "WrongScope");
        assert_eq!(
            bob.forget(b, local, &id, &READY).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(
            bob.correct(b, rev, &own, "blue", &READY).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(bob.rebuild(a, &READY).unwrap_err().code, "WrongScope");
        assert_eq!(bob.revision(a).unwrap_err().code, "WrongScope");
        assert_eq!(bob.revision(b).unwrap(), local);
        bob.rebuild(b, &READY).unwrap();
        assert_eq!(bob.read(b, &own).unwrap().unwrap().value, "gold");
        assert_eq!(alice.lookup(a, "theme").unwrap().unwrap().value, "green");
        drop(bob);
        let reopened = PersonalMemory::open(profile.path(), b).unwrap();
        assert_eq!(reopened.read(b, &own).unwrap().unwrap().value, "gold");
        assert_eq!(reopened.read(b, &id).unwrap_err().code, "WrongScope");
    }
}

#[test]
fn invalid_identities_programs_and_cancelled_edits_publish_nothing() {
    assert!(MemoryOwner::from_host(0, 1).is_err());
    assert!(MemoryOwner::from_host(2, 0).is_err());
    let profile = tempfile::tempdir().unwrap();
    let me = owner(2, 1);
    let stop = AtomicBool::new(true);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    let start = memory.revision(me).unwrap();
    assert_eq!(
        memory
            .remember(me, start, "key", "value", &stop)
            .unwrap_err()
            .code,
        "Cancelled"
    );
    for input in ["", "&calc(1+1)", "&memory(private)", "&current_input"] {
        assert!(memory.remember(me, start, "key", input, &READY).is_err());
    }
    assert_eq!(memory.revision(me).unwrap(), start);
    let id = memory.remember(me, start, "key", "value", &READY).unwrap();
    let saved = memory.revision(me).unwrap();
    assert_eq!(
        memory
            .correct(me, saved, &id, "new", &stop)
            .unwrap_err()
            .code,
        "Cancelled"
    );
    assert_eq!(
        memory.forget(me, saved, &id, &stop).unwrap_err().code,
        "Cancelled"
    );
    assert_eq!(memory.rebuild(me, &stop).unwrap_err().code, "Cancelled");
    assert_eq!(memory.revision(me).unwrap(), saved);
    drop(memory);
    let memory = PersonalMemory::open(profile.path(), me).unwrap();
    assert_eq!(memory.revision(me).unwrap(), saved);
    assert_eq!(memory.read(me, &id).unwrap().unwrap().value, "value");
}

#[test]
fn a_missing_rebuild_blob_invalidates_both_cached_views() {
    let profile = tempfile::tempdir().unwrap();
    let me = owner(1, 1);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    let id = memory
        .remember(me, memory.revision(me).unwrap(), "level", "high", &READY)
        .unwrap();
    let directory = fs::read_dir(profile.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let blob = fs::read_dir(directory.join("assets"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let saved = profile.path().join("detached");
    fs::rename(&blob, &saved).unwrap();
    assert_eq!(
        memory.rebuild(me, &READY).unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(
        memory.lookup(me, "level").unwrap_err().code,
        "ProjectionGap"
    );
    assert_eq!(memory.read(me, &id).unwrap_err().code, "ProjectionGap");
    drop(memory);
    assert!(PersonalMemory::open(profile.path(), me).is_err());
    fs::rename(saved, blob).unwrap();
    let memory = PersonalMemory::open(profile.path(), me).unwrap();
    assert_eq!(memory.read(me, &id).unwrap().unwrap().value, "high");
}

#[test]
fn fresh_explicit_relearning_never_reuses_old_fact_handles() {
    let profile = tempfile::tempdir().unwrap();
    let me = owner(21, 5);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    let old = memory
        .remember(me, memory.revision(me).unwrap(), "color", "green", &READY)
        .unwrap();
    memory
        .forget(me, memory.revision(me).unwrap(), &old, &READY)
        .unwrap();
    let fresh = memory
        .remember(me, memory.revision(me).unwrap(), "color", "red", &READY)
        .unwrap();
    assert_ne!(old, fresh);
    drop(memory);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    let current = memory.revision(me).unwrap();
    assert_eq!(
        memory.forget(me, current, &old, &READY).unwrap_err().code,
        "Missing"
    );
    assert_eq!(
        memory
            .correct(me, current, &old, "purple", &READY)
            .unwrap_err()
            .code,
        "Missing"
    );
    assert!(memory.read(me, &old).unwrap().is_none());
    assert_eq!(memory.lookup(me, "color").unwrap().unwrap().id, fresh);
    assert_eq!(memory.read(me, &fresh).unwrap().unwrap().value, "red");
}

#[test]
fn an_inconsistent_owner_label_on_disk_is_not_accepted() {
    use specimen_core::persistence::Store;
    let profile = tempfile::tempdir().unwrap();
    let me = owner(31, 7);
    let mut memory = PersonalMemory::open(profile.path(), me).unwrap();
    memory
        .remember(me, memory.revision(me).unwrap(), "key", "value", &READY)
        .unwrap();
    drop(memory);
    let directory = fs::read_dir(profile.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut store = Store::open(&directory).unwrap();
    let mut inconsistent = store.snapshot.specimen.clone();
    inconsistent["personalScope"] = serde_json::json!("other");
    store.edit(store.snapshot.revision, inconsistent).unwrap();
    drop(store);
    let result = PersonalMemory::open(profile.path(), me);
    assert!(matches!(result,Err(e) if e.code=="WrongScope"));
}

#[test]
fn same_owner_writer_is_exclusive_but_other_owners_work_concurrently() {
    let profile = tempfile::tempdir().unwrap();
    let a = owner(9, 11);
    let b = owner(9, 12);
    let mut alice = PersonalMemory::open(profile.path(), a).unwrap();
    assert!(matches!(PersonalMemory::open(profile.path(),a),Err(e) if e.code=="WriterBusy"));
    let mut bob = PersonalMemory::open(profile.path(), b).unwrap();
    let id = alice
        .remember(a, alice.revision(a).unwrap(), "place", "lake", &READY)
        .unwrap();
    bob.remember(b, bob.revision(b).unwrap(), "place", "city", &READY)
        .unwrap();
    drop(alice);
    let reopened = PersonalMemory::open(profile.path(), a).unwrap();
    assert_eq!(reopened.read(a, &id).unwrap().unwrap().value, "lake");
    assert_eq!(bob.lookup(b, "place").unwrap().unwrap().value, "city");
}
