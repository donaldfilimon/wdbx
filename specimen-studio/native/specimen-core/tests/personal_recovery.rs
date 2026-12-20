//! Interleave queued reads and edits through the trusted local host API.
//! One writer needs &mut access, so searches wait as tickets, never as borrowed hits.
use specimen_core::personal::{MemoryOwner, PersonalMemory};
use std::sync::atomic::AtomicBool;

#[test]
fn cancelled_correction_and_forget_leave_other_profiles_and_live_tickets_intact() {
    let root = tempfile::tempdir().unwrap();
    let alice = MemoryOwner::from_host(7, 11).unwrap();
    let bob = MemoryOwner::from_host(7, 12).unwrap();
    let ready = AtomicBool::new(false);
    let stop = AtomicBool::new(true);
    let mut a = PersonalMemory::open(root.path(), alice).unwrap();
    let mut b = PersonalMemory::open(root.path(), bob).unwrap();
    let key = "display units";
    let first = a
        .remember(alice, a.revision(alice).unwrap(), key, "metric", &ready)
        .unwrap();
    let second = b
        .remember(bob, b.revision(bob).unwrap(), key, "nautical", &ready)
        .unwrap();
    let baseline = b.revision(bob).unwrap();

    for (old, new) in [("metric", Some("imperial")), ("imperial", None)] {
        let before = a.revision(alice).unwrap();
        let edit = |memory: &mut PersonalMemory, cancel: &AtomicBool| match new {
            Some(value) => memory.correct(alice, before, &first, value, cancel),
            None => memory.forget(alice, before, &first, cancel),
        };
        let cancelled = a.prepare_search(alice, key, 1).unwrap();
        let live = a.prepare_search(alice, key, 1).unwrap();
        let other = b.prepare_search(bob, key, 1).unwrap();
        a.cancel_search(alice, &cancelled).unwrap();
        assert_eq!(
            a.cancel_search(alice, &other).unwrap_err().code,
            "WrongScope"
        );
        assert_eq!(edit(&mut a, &stop).unwrap_err().code, "Cancelled");
        assert_eq!(a.revision(alice).unwrap(), before);
        assert_eq!(
            a.run_search(alice, &cancelled).unwrap_err().code,
            "Cancelled"
        );
        assert_eq!(a.run_search(alice, &live).unwrap()[0].value, old);
        assert_eq!(b.search(bob, key, 1).unwrap()[0].value, "nautical");

        // Before retrying, verify the cancelled write left the durable view
        // alone. Keep Bob's writer and his queued read live throughout.
        drop(a);
        a = PersonalMemory::open(root.path(), alice).unwrap();
        assert_eq!(a.revision(alice).unwrap(), before);
        assert_eq!(a.read(alice, &first).unwrap().unwrap().value, old);
        let stale = a.prepare_search(alice, old, 1).unwrap();
        edit(&mut a, &ready).unwrap();
        let after = a.revision(alice).unwrap();
        assert_ne!(after, before);
        assert_eq!(edit(&mut a, &ready).unwrap_err().code, "Conflict");
        assert_eq!(a.run_search(alice, &stale).unwrap_err().code, "StaleJob");
        assert!(a.search(alice, old, 1).unwrap().is_empty());
        assert!(a.search(alice, "nautical", 1).unwrap().is_empty());
        let hits = b.run_search(bob, &other).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, second);
        assert_eq!(hits[0].value, "nautical");
        assert_eq!(b.revision(bob).unwrap(), baseline);

        // Neither profile may dispatch work from an earlier projection,
        // including Bob's unchanged revision. Recreate both indexes from disk.
        let a_pending = a.prepare_search(alice, key, 1).unwrap();
        let b_pending = b.prepare_search(bob, key, 1).unwrap();
        drop((a, b));
        b = PersonalMemory::open(root.path(), bob).unwrap();
        a = PersonalMemory::open(root.path(), alice).unwrap();
        assert_eq!(
            a.run_search(alice, &a_pending).unwrap_err().code,
            "StaleJob"
        );
        assert_eq!(b.run_search(bob, &b_pending).unwrap_err().code, "StaleJob");
        assert_eq!(a.revision(alice).unwrap(), after);
        assert_eq!(b.revision(bob).unwrap(), baseline);
        assert_eq!(
            a.read(alice, &first).unwrap().map(|f| f.value.as_str()),
            new
        );
        assert_eq!(
            a.search(alice, key, 1)
                .unwrap()
                .first()
                .map(|f| f.value.as_str()),
            new
        );
        assert!(a.search(alice, old, 1).unwrap().is_empty());
        assert_eq!(b.read(bob, &second).unwrap().unwrap().value, "nautical");
        assert_eq!(b.search(bob, "nautical", 1).unwrap()[0].id, second);
        assert!(b.search(bob, old, 1).unwrap().is_empty());
    }
}
