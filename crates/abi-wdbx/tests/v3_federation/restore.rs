//! Recovery is opt-in. The existing active importer supplies the negative control.

use super::*;
use abi_wdbx::v3::federation::{RecoveringImporter, RestoreError, RestorePoint};

struct Fixture {
    scratch: Scratch,
    orgs: Organizations,
    peers: PeerDirectory,
    trusts: TrustStore,
    exporter: FederationExporter,
    store: EpisodeStore,
}

impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new("restore");
        let orgs = organizations();
        let mut peers = PeerDirectory::new();
        peers.enroll(orgs.peer_a.clone()).unwrap();
        let mut trusts = TrustStore::new();
        trusts
            .grant(trust(
                orgs.peer_a.peer(),
                &[SCOPE, OTHER_SCOPE],
                ShareDirection::Import,
            ))
            .unwrap();
        let mut outgoing = TrustStore::new();
        outgoing
            .grant(trust(
                orgs.peer_b.peer(),
                &[SCOPE, OTHER_SCOPE],
                ShareDirection::Export,
            ))
            .unwrap();
        let exporter = exporter_a(&scratch, &orgs, outgoing);
        let store = open_store(&scratch.child("store"));
        Self {
            scratch,
            orgs,
            peers,
            trusts,
            exporter,
            store,
        }
    }

    fn record(&mut self, seed: u8) -> ForeignRecord {
        let digest = append_candidate(&mut self.store, &format!("case_{seed}"), seed);
        foreign_record(&self.orgs.org_a, &self.store, &digest)
    }

    fn export(&mut self, records: &[ForeignRecord], checkpoint: u64) -> ExportBundle {
        self.exporter
            .export_bundle(self.orgs.peer_b.peer(), records, checkpoint)
            .unwrap()
    }

    fn recover(&self) -> RecoveringImporter {
        FederationImporter::open_recovering(
            self.scratch.child("restore"),
            self.orgs.peer_b.clone(),
            self.orgs.peer_a.clone(),
            SCOPE,
        )
        .unwrap()
    }
}

fn files(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(path)
        .unwrap()
        .map(|item| {
            let entry = item.unwrap();
            assert!(entry.file_type().unwrap().is_file());
            (entry.file_name().into(), fs::read(entry.path()).unwrap())
        })
        .collect()
}

fn restore_from(destination: &Path, backup: &BTreeMap<PathBuf, Vec<u8>>) {
    fs::create_dir(destination).unwrap();
    for (name, bytes) in backup {
        fs::write(destination.join(name), bytes).unwrap();
    }
}

fn interrupt_and_resume(
    f: &Fixture,
    mut recovery: RecoveringImporter,
    latest: &ExportBundle,
    owner: &RestorePoint<'_>,
) {
    let restored = f.scratch.child("restore");
    assert!(matches!(
        recovery
            .import_limited(&f.peers, &f.trusts, latest, 1)
            .unwrap(),
        ImportOutcome::Interrupted { applied: 1, .. }
    ));
    drop(recovery);
    let partial = files(&restored);
    let mut recovery = f.recover();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, Some(owner))
            .unwrap_err(),
        RestoreError::Incomplete
    );
    assert_eq!(files(&restored), partial);
    assert_eq!(
        recovery.import(&f.peers, &f.trusts, latest).unwrap(),
        ImportOutcome::Imported {
            applied: 1,
            skipped: 3
        }
    );
    drop(recovery);
}

#[test]
fn old_backup_stays_closed_during_interruption_then_serves_only_current_survivors() {
    let mut f = Fixture::new();
    let removed = f.record(1);
    let keep = f.record(2);
    let omitted = f.record(3);
    let initial = f.export(&[removed.clone(), keep.clone(), omitted.clone()], 1);
    let mut active = importer_b(&f.scratch, &f.orgs, f.trusts.clone());
    active.import(&initial).unwrap();
    let receipt = active
        .import_receipt(&f.orgs.org_a, &removed.episode_digest)
        .unwrap();
    let survivor = active
        .import_receipt(&f.orgs.org_a, &keep.episode_digest)
        .unwrap();
    drop(active);
    let backup = files(&f.scratch.child("importer_b"));
    let restored = f.scratch.child("restore");
    restore_from(&restored, &backup);
    let recovery = f.recover();
    let current = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &initial)
        .unwrap();
    let view = recovery
        .reconciled_view(&f.peers, &f.trusts, Some(&current))
        .unwrap();
    assert_eq!(view.served_record(&removed.episode_digest), Some(&removed));
    assert_eq!(view.served_records().len(), 3);
    assert_eq!(files(&restored), backup);

    append_forgetting(&mut f.store, "forget", removed.episode_digest);
    f.exporter.record_deletion(&removed.episode_digest).unwrap();
    assert!(matches!(
        f.exporter.restore_point(f.orgs.peer_b.peer(), &initial),
        Err(FederationError::StaleWatermark)
    ));
    let first = f.record(4);
    let second = f.record(5);
    // The deleted ID is intentionally present in the evidence bundle.
    let latest = f.export(
        &[removed.clone(), keep.clone(), first.clone(), second.clone()],
        2,
    );
    let owner = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &latest)
        .unwrap();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, None)
            .unwrap_err(),
        RestoreError::OwnerUnavailable
    );
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, Some(&owner))
            .unwrap_err(),
        RestoreError::Incomplete
    );
    assert_eq!(files(&restored), backup);
    // The historical backup alone lacks current owner evidence.
    let raw = importer_b(&f.scratch, &f.orgs, f.trusts.clone());
    assert!(
        raw.served_record(&f.orgs.org_a, &removed.episode_digest)
            .is_some()
    );
    drop(raw);
    interrupt_and_resume(&f, recovery, &latest, &owner);
    let complete = files(&restored);
    for _ in 0..2 {
        let mut reopened = f.recover();
        assert_eq!(
            reopened.import(&f.peers, &f.trusts, &latest).unwrap(),
            ImportOutcome::AlreadyImported
        );
        let view = reopened
            .reconciled_view(&f.peers, &f.trusts, Some(&owner))
            .unwrap();
        assert!(view.served_record(&removed.episode_digest).is_none());
        assert!(view.served_record(&omitted.episode_digest).is_none());
        assert_eq!(view.served_records().len(), 3);
        for record in [&keep, &first, &second] {
            assert_eq!(view.served_record(&record.episode_digest), Some(record));
        }
        assert_eq!(files(&restored), complete);
    }
    // Trusted fixture inspection after the recovering handle has closed.
    let inspected =
        FederationImporter::open(&restored, f.orgs.peer_b.clone(), f.peers, f.trusts).unwrap();
    assert_eq!(
        inspected.import_receipt(&f.orgs.org_a, &removed.episode_digest),
        Some(receipt)
    );
    assert_eq!(
        inspected.import_receipt(&f.orgs.org_a, &keep.episode_digest),
        Some(survivor)
    );
    assert_eq!(files(&restored), complete);
}

#[test]
fn checkpoint_and_watermark_must_advance_independently() {
    let mut f = Fixture::new();
    let target = f.record(1);
    let keep = f.record(2);
    let old = f.export(&[target.clone(), keep.clone()], 1);
    let mut recovery = f.recover();
    recovery.import(&f.peers, &f.trusts, &old).unwrap();
    let next = f.export(std::slice::from_ref(&keep), 2);
    assert_eq!(
        old.manifest.deletion_watermark,
        next.manifest.deletion_watermark
    );
    assert!(matches!(
        f.exporter.restore_point(f.orgs.peer_b.peer(), &old),
        Err(FederationError::StaleCheckpoint)
    ));
    let position = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &next)
        .unwrap();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, Some(&position))
            .unwrap_err(),
        RestoreError::Incomplete
    );
    recovery.import(&f.peers, &f.trusts, &next).unwrap();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, Some(&position))
            .unwrap()
            .served_records(),
        [&keep]
    );
    append_forgetting(&mut f.store, "forget", target.episode_digest);
    f.exporter.record_deletion(&target.episode_digest).unwrap();
    assert!(matches!(
        f.exporter.restore_point(f.orgs.peer_b.peer(), &next),
        Err(FederationError::StaleWatermark)
    ));
}

#[test]
fn current_reads_recheck_live_trust_and_bound_identities() {
    let mut f = Fixture::new();
    let keep = f.record(1);
    let data = f.export(&[keep], 1);
    let mut recovery = f.recover();
    recovery.import(&f.peers, &f.trusts, &data).unwrap();
    let owner = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &data)
        .unwrap();
    let before = files(&f.scratch.child("restore"));
    let (_, changed_peer) = peer_with(9, &f.orgs.org_a, ResidencyClass::Unrestricted);
    let changed_origin = PeerIdentity::new(
        f.orgs.peer_a.key(),
        organization("different"),
        f.orgs.peer_a.residency(),
    );
    for (local, sender, scope) in [
        (f.orgs.peer_a.clone(), f.orgs.peer_a.clone(), SCOPE),
        (f.orgs.peer_b.clone(), changed_peer, SCOPE),
        (f.orgs.peer_b.clone(), changed_origin, SCOPE),
        (f.orgs.peer_b.clone(), f.orgs.peer_a.clone(), OTHER_SCOPE),
    ] {
        let mismatched =
            FederationImporter::open_recovering(f.scratch.child("restore"), local, sender, scope)
                .unwrap();
        assert_eq!(
            mismatched
                .reconciled_view(&f.peers, &f.trusts, Some(&owner))
                .unwrap_err(),
            RestoreError::BindingMismatch
        );
    }
    assert_eq!(
        recovery
            .reconciled_view(&PeerDirectory::new(), &f.trusts, Some(&owner))
            .unwrap_err(),
        RestoreError::Federation(FederationError::UnknownPeer)
    );
    let mut narrower = TrustStore::new();
    narrower
        .grant(trust(
            f.orgs.peer_a.peer(),
            &[OTHER_SCOPE],
            ShareDirection::Import,
        ))
        .unwrap();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &narrower, Some(&owner))
            .unwrap_err(),
        RestoreError::Federation(FederationError::GrantScopeMismatch)
    );
    f.trusts.revoke(f.orgs.peer_a.peer()).unwrap();
    assert_eq!(
        recovery
            .reconciled_view(&f.peers, &f.trusts, Some(&owner))
            .unwrap_err(),
        RestoreError::Federation(FederationError::TrustRevoked)
    );
    assert_eq!(
        recovery.import(&f.peers, &f.trusts, &data).unwrap_err(),
        RestoreError::Federation(FederationError::TrustRevoked)
    );
    assert_eq!(files(&f.scratch.child("restore")), before);
}

#[test]
fn mixed_scopes_and_other_scope_progress_cannot_supply_a_view() {
    let mut f = Fixture::new();
    let keep = f.record(1);
    let mut other = f.record(2);
    other.scope = OTHER_SCOPE.into();
    assert_eq!(
        f.exporter
            .export_bundle(f.orgs.peer_b.peer(), &[keep.clone(), other.clone()], 1)
            .unwrap_err(),
        FederationError::ScopeMismatch
    );
    let current = f.export(&[keep], 1);
    let unrelated = f.export(&[other], 2);
    let mut restore = f.recover();
    assert_eq!(
        restore.import(&f.peers, &f.trusts, &unrelated).unwrap_err(),
        RestoreError::BindingMismatch
    );
    let point = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &unrelated)
        .unwrap();
    assert_eq!(
        restore
            .reconciled_view(&f.peers, &f.trusts, Some(&point))
            .unwrap_err(),
        RestoreError::BindingMismatch
    );
    let active = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &current)
        .unwrap();
    assert_eq!(
        restore
            .reconciled_view(&f.peers, &f.trusts, Some(&active))
            .unwrap_err(),
        RestoreError::Incomplete
    );

    restore.import(&f.peers, &f.trusts, &current).unwrap();
    assert_eq!(
        restore
            .reconciled_view(&f.peers, &f.trusts, Some(&active))
            .unwrap()
            .served_records()
            .len(),
        1
    );
    let mut other_restore = FederationImporter::open_recovering(
        f.scratch.child("restore"),
        f.orgs.peer_b.clone(),
        f.orgs.peer_a.clone(),
        OTHER_SCOPE,
    )
    .unwrap();
    other_restore
        .import(&f.peers, &f.trusts, &unrelated)
        .unwrap();
    // Progress is per-origin. Another scope's higher checkpoint never grants this scope.
    assert_eq!(
        restore
            .reconciled_view(&f.peers, &f.trusts, Some(&active))
            .unwrap_err(),
        RestoreError::Incomplete
    );
}

#[test]
fn later_checkpoint_sidecar_cannot_stand_in_for_missing_deletions() {
    let mut f = Fixture::new();
    let target = f.record(1);
    let keep = f.record(2);
    let first = f.export(&[target.clone(), keep.clone()], 1);
    let mut active = importer_b(&f.scratch, &f.orgs, f.trusts.clone());
    active.import(&first).unwrap();
    let early = files(&f.scratch.child("importer_b"));

    append_forgetting(&mut f.store, "forget", target.episode_digest);
    f.exporter.record_deletion(&target.episode_digest).unwrap();
    let latest = f.export(&[target, keep], 2);
    active.import(&latest).unwrap();
    drop(active);
    let current = f
        .exporter
        .restore_point(f.orgs.peer_b.peer(), &latest)
        .unwrap();
    let mut mixed = files(&f.scratch.child("importer_b"));
    let ledger = Path::new("federation.v1.foreign.jsonl");
    assert_ne!(mixed[ledger], early[ledger]);
    mixed.insert(ledger.to_owned(), early[ledger].clone());
    let restored = f.scratch.child("restore");
    restore_from(&restored, &mixed);
    for _ in 0..2 {
        let recovery = f.recover();
        assert_eq!(
            recovery
                .reconciled_view(&f.peers, &f.trusts, Some(&current))
                .unwrap_err(),
            RestoreError::Incomplete
        );
        assert_eq!(files(&restored), mixed);
    }
}
