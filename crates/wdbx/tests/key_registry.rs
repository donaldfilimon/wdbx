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
