//! Revocation is one-way: later key events must never make a revoked or compromised key valid.

use wdbx::{KeyCheckOutcome, KeyRegistry, KeyStatus};

#[test]
fn rotating_after_revoking_the_active_key_keeps_it_revoked() {
    let mut reg = KeyRegistry::in_memory_ephemeral();
    let old = reg.active_signer().key_id.clone();
    reg.revoke(&old, 100, false, "lost laptop".into()).unwrap();

    reg.rotate(200, Some("replace revoked key".into()));

    assert_eq!(reg.check_key_at(&old, 150), KeyCheckOutcome::RevokedAtTime);
    let rec = reg.get(&old).unwrap();
    assert_eq!(rec.status, KeyStatus::Revoked);
    assert_eq!(rec.revoked_at_ms, Some(100));
}

#[test]
fn a_second_revocation_never_clears_compromised_or_moves_the_revocation_later() {
    let mut reg = KeyRegistry::in_memory_ephemeral();
    let key = reg.active_signer().key_id.clone();
    reg.revoke(&key, 100, true, "stolen".into()).unwrap();

    reg.revoke(&key, 500, false, "cleanup".into()).unwrap();

    assert_eq!(reg.check_key_at(&key, 300), KeyCheckOutcome::Compromised);
    let rec = reg.get(&key).unwrap();
    assert!(rec.compromised);
    assert_eq!(rec.revoked_at_ms, Some(100));
}

#[test]
fn a_later_revocation_can_still_move_the_revocation_earlier() {
    let mut reg = KeyRegistry::in_memory_ephemeral();
    let key = reg.active_signer().key_id.clone();
    reg.revoke(&key, 500, false, "first report".into()).unwrap();

    reg.revoke(&key, 100, false, "leak found earlier".into())
        .unwrap();

    assert_eq!(reg.check_key_at(&key, 300), KeyCheckOutcome::RevokedAtTime);
}

#[cfg(unix)]
#[test]
fn a_group_or_world_readable_key_store_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys.cbor");
    KeyRegistry::load_or_create(&path, 0).unwrap();
    // Created owner-only, and reloads fine.
    KeyRegistry::load_or_create(&path, 0).unwrap();

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let err = KeyRegistry::load_or_create(&path, 0).expect_err("must refuse");
    assert!(err.to_string().contains("owner-only"), "{err}");
}
