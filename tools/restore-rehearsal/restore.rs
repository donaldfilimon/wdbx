//! Synthetic consumer test. All state lives under a fresh, non-serving directory.
#![forbid(unsafe_code)]

use abi_wdbx::v3::episode::{
    ActorKind, ActorRef, ConstitutionalQuery, DerivedCopyKind, EpisodeEvent, EpisodeSource,
    EpisodeStore, EpisodeStoreError, EpisodeWrite, EvidenceLevel, GuildEpisodePolicy, MemberScope,
    MemoryCandidate, MemoryClass, ObjectKeyRef, RedactionRequest, RetentionClass, StorePolicy,
};
use abi_wdbx::v3::federation::{
    BilateralTrust, EvidenceClass, ExportBundle, FederationError, FederationExporter,
    FederationImporter, ForeignRecord, ImportOutcome, OrganizationId, PeerDirectory, PeerIdentity,
    PeerKey, ResidencyClass, ShareDirection, ShareGrant, TrustStore,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

type Id = [u8; 32];
const GUILD: &str = "fixture_guild";
const OTHER: &str = "other_guild";

fn fresh(name: &str) -> PathBuf {
    let root =
        PathBuf::from(std::env::var_os("WDBX_SYNTHETIC_PARENT").expect("use run.py")).join(name);
    fs::create_dir(&root).unwrap();
    root
}

fn actor(id: &str, kind: ActorKind) -> ActorRef {
    ActorRef {
        principal_id: id.into(),
        kind,
    }
}

fn owner() -> ActorRef {
    actor("fixture_owner", ActorKind::GuildOwner)
}

fn open(root: &Path) -> EpisodeStore {
    let guild = |names: &[&str]| GuildEpisodePolicy {
        learning_enabled: true,
        policy_version: "fixture_v1".into(),
        token_budget: 64,
        storage_budget_bytes: 1_048_576,
        current_consent_epoch: None,
        retention_ttl_ms: Some(3_600_000),
        retention_windows: None,
        authorized_principals: Some(names.iter().map(|name| (*name).to_owned()).collect()),
    };
    let policy = StorePolicy {
        contract_revision: 2,
        contract_digest: [9; 32],
        guilds: BTreeMap::from([
            (
                GUILD.into(),
                guild(&["fixture_owner", "writer", "reader", "wdbx-retention-expiry"]),
            ),
            (OTHER.into(), guild(&["other_owner"])),
        ]),
    };
    EpisodeStore::open(root.join("origin"), policy).unwrap()
}

fn append(store: &mut EpisodeStore, mut event: EpisodeWrite) -> Id {
    event.expected_commitment = Some(store.preview_commitment(&event).unwrap());
    store.propose_write(&event).unwrap().episode_digest
}

fn remember(store: &mut EpisodeStore, n: u8, member: bool) -> Id {
    append(
        store,
        EpisodeWrite {
            request_id: format!("request_{n}"),
            operation_id: format!("operation_{n}"),
            contract_revision: 2,
            contract_digest: [9; 32],
            guild_ref: GUILD.into(),
            consent_epoch: None,
            source_type: EpisodeSource::LocalRuntime,
            policy_version: "fixture_v1".into(),
            evidence_level: EvidenceLevel::C0,
            event: EpisodeEvent::MemoryCandidate {
                recorded_by: actor("writer", ActorKind::Service),
                candidate: MemoryCandidate {
                    class: MemoryClass::Fact,
                    retention: if member {
                        RetentionClass::Operational
                    } else {
                        RetentionClass::Durable
                    },
                    payload_commitment: [n; 32],
                    payload_bytes: 64,
                    dimension: None,
                    embedding_version: None,
                    member_scoped: member,
                    supersedes: None,
                    forgets: None,
                },
            },
            token_cost: 1,
            expected_commitment: None,
            quiet: false,
        },
    )
}

fn redaction(id: Id, actor: ActorRef) -> RedactionRequest {
    RedactionRequest {
        guild_ref: GUILD.into(),
        target_digest: id,
        kinds: vec![
            DerivedCopyKind::IndexEntry,
            DerivedCopyKind::Export,
            DerivedCopyKind::Cache,
        ],
        actor,
    }
}

fn expire(store: &mut EpisodeStore, id: Id) -> Id {
    let deadline = store
        .retention_state(GUILD, &id)
        .unwrap()
        .unwrap()
        .expires_at
        .unwrap();
    assert!(
        store
            .due_expirations(GUILD, deadline - 1)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.due_expirations(GUILD, deadline).unwrap(), [id]);
    let mut writes = store
        .expiry_writes(GUILD, deadline, "expiry", "expiry_op")
        .unwrap();
    assert_eq!(writes.len(), 1);
    let tombstone = append(store, writes.pop().unwrap());
    assert!(store.due_expirations(GUILD, deadline).unwrap().is_empty());
    let plan = store.gc_plan(GUILD, deadline).unwrap();
    assert_eq!(plan.retained_tombstones, [tombstone]);
    assert_eq!(plan.reclaimable, [id]);
    // Do not apply the plan. No media, key or copy destruction is part of this test.
    tombstone
}

fn visible(store: &EpisodeStore, caller: &ActorRef) -> Vec<Id> {
    store
        .query_for(caller, &ConstitutionalQuery::new(GUILD, 32))
        .unwrap()
        .results
        .into_iter()
        .map(|hit| hit.episode_digest)
        .collect()
}

#[test]
fn origin_scope_and_expiry_survive_interruption_before_consumer_confirmation() {
    let root = fresh("scope");
    let mut store = open(&root);
    let target = remember(&mut store, 1, true);
    let keep = remember(&mut store, 2, false);
    let peer = actor("other_owner", ActorKind::GuildOwner);
    let reader = actor("reader", ActorKind::HumanSubject);
    assert_eq!(visible(&store, &owner()), [target, keep]);
    assert_eq!(visible(&store, &reader), [keep]);
    assert!(matches!(
        store.find_receipt_for(&reader, GUILD, Some(MemberScope::Member), &target),
        Err(EpisodeStoreError::InvalidTransition)
    ));
    assert!(matches!(
        store.query_for(&peer, &ConstitutionalQuery::new(GUILD, 32)),
        Err(EpisodeStoreError::InvalidTransition)
    ));
    assert!(store.decide_redaction(&redaction(target, owner())).is_err());
    let tombstone = expire(&mut store, target);
    for denied in [peer, actor("writer", ActorKind::Service)] {
        assert!(matches!(
            store.commit_redaction(&redaction(target, denied)),
            Err(EpisodeStoreError::InvalidTransition)
        ));
        assert!(store.redaction_state(GUILD, &target).unwrap().is_none());
    }
    let request = redaction(target, owner());
    let receipt = store.commit_redaction(&request).unwrap();
    assert_eq!(receipt.requested, request.kinds);
    drop(store);
    for _ in 0..2 {
        let mut reopened = open(&root);
        assert_eq!(
            reopened
                .redaction_state(GUILD, &target)
                .unwrap()
                .unwrap()
                .kinds,
            request.kinds
        );
        let retry = reopened.commit_redaction(&request).unwrap();
        assert!(retry.requested.is_empty());
        assert_eq!(retry.already_requested, request.kinds);
        let synthetic_object = ObjectKeyRef {
            tenant: "fixture_tenant".into(),
            key_id: "fixture_object".into(),
        };
        assert!(
            reopened
                .object_key_destruction_state(GUILD, &synthetic_object)
                .unwrap()
                .is_none()
        );
        for id in [target, tombstone, keep] {
            assert_eq!(
                reopened
                    .find_receipt_for(&owner(), GUILD, None, &id)
                    .unwrap()
                    .unwrap()
                    .episode_digest,
                id
            );
        }
        let active = visible(&reopened, &owner());
        assert!(active.contains(&keep));
        assert!(!active.contains(&target));
    }
    println!(
        "Origin: scoped reads, TTL boundary, retained tombstone and one request for three copy kinds. Consumer confirmations outstanding."
    );
}

struct Peers {
    origin: OrganizationId,
    sender: PeerIdentity,
    receiver: PeerIdentity,
}

impl Peers {
    fn new() -> Self {
        let origin = OrganizationId::new("fixture_a").unwrap();
        let identity = |n, org| {
            PeerIdentity::new(
                PeerKey::from_seed([n; 32]).verifying(),
                org,
                ResidencyClass::Unrestricted,
            )
        };
        Self {
            sender: identity(1, origin.clone()),
            receiver: identity(2, OrganizationId::new("fixture_b").unwrap()),
            origin,
        }
    }

    fn enroll(
        peer: &PeerIdentity,
        scope: &str,
        way: ShareDirection,
    ) -> (PeerDirectory, TrustStore) {
        let mut peers = PeerDirectory::new();
        peers.enroll(peer.clone()).unwrap();
        let grant = ShareGrant::new(
            BTreeSet::from([scope.to_owned()]),
            BTreeSet::from([EvidenceClass::MemoryCandidate]),
            way,
            ResidencyClass::Unrestricted,
        )
        .unwrap();
        let mut trusts = TrustStore::new();
        trusts
            .grant(BilateralTrust::new(peer.peer().clone(), grant, 1))
            .unwrap();
        (peers, trusts)
    }

    fn exporter(&self, root: &Path) -> FederationExporter {
        let (peers, trusts) = Self::enroll(&self.receiver, GUILD, ShareDirection::Export);
        FederationExporter::open(
            root.join("exporter"),
            self.sender.clone(),
            PeerKey::from_seed([1; 32]),
            peers,
            trusts,
        )
        .unwrap()
    }

    fn importer(&self, path: &Path, scope: &str) -> FederationImporter {
        let (peers, trusts) = Self::enroll(&self.sender, scope, ShareDirection::Import);
        FederationImporter::open(path, self.receiver.clone(), peers, trusts).unwrap()
    }

    fn project(&self, store: &EpisodeStore, ids: &[Id]) -> Vec<ForeignRecord> {
        ids.iter()
            .map(|id| {
                let receipt = store
                    .find_receipt_for(&owner(), GUILD, None, id)
                    .unwrap()
                    .unwrap();
                ForeignRecord::from_receipt(&self.origin, &receipt, None).unwrap()
            })
            .collect()
    }
}

// Only the closed, synthetic peer's own durable files are backed up. No
// secrets, profile paths or operator-supplied data enter this fixture.
fn snapshot(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        assert!(entry.file_type().unwrap().is_file());
        let target = destination.join(entry.file_name());
        fs::copy(entry.path(), &target).unwrap();
        assert_eq!(fs::read(entry.path()).unwrap(), fs::read(target).unwrap());
    }
}

fn progress(peer: &FederationImporter, origin: &OrganizationId) -> (u64, u64) {
    (
        peer.highest_checkpoint(origin),
        peer.applied_deletion_watermark(origin),
    )
}

// A test oracle for a single owner and scope. The live exporter supplies both
// numbers independently of the backup. Matching counters are necessary here,
// never a permission decision or a multi-scope consistency guarantee.
#[derive(Clone, Copy)]
struct OwnerPosition<'a> {
    origin: &'a OrganizationId,
    scope: &'a str,
    checkpoint: u64,
    watermark: u64,
}

fn owner_position<'a>(owner: &FederationExporter, bundle: &'a ExportBundle) -> OwnerPosition<'a> {
    let manifest = &bundle.manifest;
    assert_eq!(owner.local().organization(), &manifest.origin);
    assert_eq!(
        owner.export_binding(manifest.checkpoint),
        Some(bundle.digest())
    );
    assert_eq!(owner.deletion_watermark(), manifest.deletion_watermark);
    OwnerPosition {
        origin: &manifest.origin,
        scope: &manifest.scope,
        checkpoint: manifest.checkpoint,
        watermark: owner.deletion_watermark(),
    }
}

fn matches_owner(
    peer: &FederationImporter,
    origin: &OrganizationId,
    scope: &str,
    position: Option<OwnerPosition<'_>>,
) -> bool {
    position.is_some_and(|expected| {
        expected.origin == origin
            && expected.scope == scope
            && expected.checkpoint > 0
            && progress(peer, origin) == (expected.checkpoint, expected.watermark)
    })
}

// Negative control only. An isolated old peer cannot know today's origin
// position. This reads synthetic metadata in the test, with no client attached.
fn assert_restore_needs_reconciliation(
    peer: &FederationImporter,
    origin: &OrganizationId,
    target: Id,
) {
    assert_eq!(progress(peer, origin), (1, 0));
    assert!(peer.served_record(origin, &target).is_some());
    assert!(
        peer.served_records(GUILD)
            .iter()
            .any(|record| record.episode_digest == target)
    );
}

#[test]
fn old_peer_interrupted_then_reconciled_tracks_deletion_without_losing_other_records() {
    let root = fresh("recovery");
    let peers = Peers::new();
    let origin = &peers.origin;
    let current = root.join("current");
    let backup = root.join("backup");
    let restored = root.join("restored");
    let mut store = open(&root);
    let target = remember(&mut store, 1, true);
    let keep = remember(&mut store, 2, false);
    let previous = peers.project(&store, &[target, keep]);
    let mut exporter = peers.exporter(&root);
    let before = exporter
        .export_bundle(peers.receiver.peer(), &previous, 1)
        .unwrap();
    let initial = owner_position(&exporter, &before);
    let mut peer = peers.importer(&current, GUILD);
    assert_eq!(
        peer.import(&before).unwrap(),
        ImportOutcome::Imported {
            applied: 2,
            skipped: 0
        }
    );
    let target_receipt = peer.import_receipt(origin, &target).unwrap();
    let keep_receipt = peer.import_receipt(origin, &keep).unwrap();
    assert!(matches_owner(&peer, origin, GUILD, Some(initial)));
    assert!(!matches_owner(&peer, origin, GUILD, None));
    assert!(!matches_owner(&peer, origin, OTHER, Some(initial)));
    assert!(!matches_owner(
        &peer,
        peers.receiver.organization(),
        GUILD,
        Some(initial)
    ));
    // Check either lag independently, without changing real peer state.
    for ahead in [
        OwnerPosition {
            checkpoint: 2,
            ..initial
        },
        OwnerPosition {
            watermark: 1,
            ..initial
        },
    ] {
        assert!(!matches_owner(&peer, origin, GUILD, Some(ahead)));
    }
    drop(peer);
    snapshot(&current, &backup);

    // The origin's forget and consumer request have committed. Publication has not.
    let tombstone = expire(&mut store, target);
    let request = redaction(target, owner());
    store.commit_redaction(&request).unwrap();
    drop(store);
    drop(exporter);
    // A second, isolated export of the old checkpoint can carry a newer
    // checkpoint number while its deletion log is still one event behind.
    let lagging = root.join("lagging");
    fs::create_dir(&lagging).unwrap();
    snapshot(&root.join("exporter"), &lagging.join("exporter"));
    let late = peers
        .exporter(&lagging)
        .export_bundle(peers.receiver.peer(), &previous, 3)
        .unwrap();
    assert_eq!(
        (late.manifest.checkpoint, late.manifest.deletion_watermark),
        (3, 0)
    );
    let mut store = open(&root);
    assert!(!visible(&store, &owner()).contains(&target));
    assert_eq!(
        store
            .redaction_state(GUILD, &target)
            .unwrap()
            .unwrap()
            .kinds,
        request.kinds
    );
    assert!(
        store
            .find_receipt_for(&owner(), GUILD, None, &tombstone)
            .unwrap()
            .is_some()
    );
    let mut exporter = peers.exporter(&root);
    assert_eq!(exporter.export_binding(1), Some(before.digest()));
    assert_eq!(exporter.deletion_watermark(), 0);
    assert_eq!(exporter.record_deletion(&target).unwrap(), 1);
    drop(exporter);
    let mut exporter = peers.exporter(&root);
    assert_eq!(exporter.record_deletion(&target).unwrap(), 1);

    let new_a = remember(&mut store, 3, false);
    let new_b = remember(&mut store, 4, false);
    let updated = peers.project(&store, &[keep, new_a, new_b]);
    let after = exporter
        .export_bundle(peers.receiver.peer(), &updated, 2)
        .unwrap();
    let latest = owner_position(&exporter, &after);
    let required = (latest.checkpoint, latest.watermark);
    assert_eq!(required, (2, 1));
    assert_eq!(after.manifest.deletion_watermark, required.1);
    assert_eq!(after.manifest.deletions.len(), 1);
    assert_eq!(after.manifest.deletions[0].episode_digest, target);

    let mut current_peer = peers.importer(&current, GUILD);
    assert!(!matches_owner(&current_peer, origin, GUILD, Some(latest)));
    current_peer.import(&after).unwrap();
    assert!(matches_owner(&current_peer, origin, GUILD, Some(latest)));
    assert!(current_peer.served_record(origin, &target).is_none());
    // Restore an actual closed peer snapshot, not just an old bundle.
    snapshot(&backup, &restored);
    let mut wrong_scope = peers.importer(&restored, OTHER);
    assert_eq!(
        wrong_scope.import(&after).unwrap_err(),
        FederationError::GrantScopeMismatch
    );
    assert_eq!(progress(&wrong_scope, origin), (1, 0));
    drop(wrong_scope);

    let mut isolated = peers.importer(&restored, GUILD);
    assert!(!matches_owner(&isolated, origin, GUILD, None));
    assert!(!matches_owner(&isolated, origin, GUILD, Some(latest)));
    // A position from the same backup would be a false positive.
    assert!(matches_owner(&isolated, origin, GUILD, Some(initial)));
    assert_restore_needs_reconciliation(&isolated, origin, target);
    assert!(matches!(
        isolated.import_limited(&after, 1).unwrap(),
        ImportOutcome::Interrupted { applied: 1, .. }
    ));
    drop(isolated);
    let mut isolated = peers.importer(&restored, GUILD);
    assert!(!matches_owner(&isolated, origin, GUILD, Some(latest)));
    assert_restore_needs_reconciliation(&isolated, origin, target);
    let imported = [new_a, new_b].map(|id| isolated.import_receipt(origin, &id));
    assert_eq!(imported.iter().flatten().count(), 1);
    assert_eq!(
        isolated.import(&after).unwrap(),
        ImportOutcome::Imported {
            applied: 1,
            skipped: 2
        }
    );
    drop(isolated);

    for _ in 0..2 {
        let mut checked = peers.importer(&restored, GUILD);
        // Test harness compares against the independently observed current
        // origin and a continuously updated peer before checking either view.
        assert!(matches_owner(&checked, origin, GUILD, Some(latest)));
        assert_eq!(
            checked.import(&after).unwrap(),
            ImportOutcome::AlreadyImported
        );
        assert_eq!(
            checked.import(&before).unwrap_err(),
            FederationError::StaleCheckpoint
        );
        assert_eq!(
            checked.import(&late).unwrap_err(),
            FederationError::StaleWatermark
        );
        assert_eq!(progress(&checked, origin), required);
        assert!(checked.record_state(origin, &target).unwrap().forgotten);
        assert!(checked.served_record(origin, &target).is_none());
        let served = checked.served_records(GUILD);
        assert_eq!(served.len(), 3);
        assert_eq!(
            served
                .iter()
                .map(|record| record.episode_digest)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([keep, new_a, new_b])
        );
        assert!(checked.served_records(OTHER).is_empty());
        for id in [keep, new_a, new_b] {
            assert_eq!(
                checked.served_record(origin, &id),
                current_peer.served_record(origin, &id)
            );
        }
        assert_eq!(
            checked.import_receipt(origin, &target).unwrap(),
            target_receipt
        );
        assert_eq!(checked.import_receipt(origin, &keep).unwrap(), keep_receipt);
        for receipt in imported.iter().flatten() {
            assert_eq!(
                checked
                    .import_receipt(origin, &receipt.episode_digest)
                    .as_ref(),
                Some(receipt)
            );
        }
    }
    println!(
        "Restored peer: stale (1,0) through interruption. After (2,1), a (3,0) import is refused. Both views omit target on two reopens. Prior synthetic backup still retained."
    );
}
