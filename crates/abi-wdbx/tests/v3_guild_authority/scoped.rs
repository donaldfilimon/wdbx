//! Guild-scoped authority on the live write gate (approvals and `resolves`
//! edges) and on the caller-authenticated `*_for` read APIs.

use super::*;

fn candidate_with_scope(seed: u8, member_scoped: bool) -> MemoryCandidate {
    MemoryCandidate {
        member_scoped,
        ..candidate(seed)
    }
}

fn memory_with_scope(
    guild_ref: &str,
    request_id: &str,
    operation_id: &str,
    seed: u8,
    member_scoped: bool,
) -> EpisodeWrite {
    write(
        guild_ref,
        request_id,
        operation_id,
        EpisodeEvent::MemoryCandidate {
            recorded_by: actor(SERVICE, ActorKind::Service),
            candidate: candidate_with_scope(seed, member_scoped),
        },
    )
}

fn proposal_write(
    guild_ref: &str,
    request_id: &str,
    operation_id: &str,
    requested_by: &str,
) -> EpisodeWrite {
    write(
        guild_ref,
        request_id,
        operation_id,
        EpisodeEvent::Proposal {
            requested_by: actor(requested_by, ActorKind::HumanSubject),
            proposed_by: actor(SERVICE, ActorKind::Service),
        },
    )
}

fn approval_write(
    guild_ref: &str,
    request_id: &str,
    operation_id: &str,
    approved_by: ActorRef,
) -> EpisodeWrite {
    write(
        guild_ref,
        request_id,
        operation_id,
        EpisodeEvent::Approval { approved_by },
    )
}

fn quarantine_write(
    guild_ref: &str,
    request_id: &str,
    operation_id: &str,
    target: [u8; 32],
) -> EpisodeWrite {
    write(
        guild_ref,
        request_id,
        operation_id,
        EpisodeEvent::MemoryEdge {
            recorded_by: actor(SERVICE, ActorKind::Service),
            edge: MemoryEdge {
                kind: MemoryEdgeKind::Quarantines,
                target,
                counterpart: None,
                reason: EdgeReason::SourceUntrusted,
            },
        },
    )
}

fn resolve_write(
    guild_ref: &str,
    request_id: &str,
    operation_id: &str,
    edge_digest: [u8; 32],
    recorded_by: ActorRef,
) -> EpisodeWrite {
    write(
        guild_ref,
        request_id,
        operation_id,
        EpisodeEvent::MemoryEdge {
            recorded_by,
            edge: MemoryEdge {
                kind: MemoryEdgeKind::Resolves,
                target: edge_digest,
                counterpart: None,
                reason: EdgeReason::ReviewedValid,
            },
        },
    )
}

fn assert_write_refused_all_gates(
    store: &mut EpisodeStore,
    event: &EpisodeWrite,
    principal_id: &str,
    guild_ref: &str,
) {
    let preview_err = store
        .preview_commitment(event)
        .expect_err("preview must refuse");
    let decide_err = store.decide_write(event).expect_err("decide must refuse");
    let propose_err = store
        .propose_write(event)
        .expect_err("propose_write must refuse");
    for error in [&preview_err, &decide_err, &propose_err] {
        assert_refusal(error);
        assert_leaks_nothing(error, principal_id, guild_ref);
    }
}

/// Guild A's owner cannot approve an operation in Guild B (whether Guild B has
/// its own authority map or relies on store-wide scoping), while authorized
/// principals in each guild succeed and historical approvals survive policy
/// rotation on reopen.
#[test]
fn guild_a_owner_cannot_approve_operation_in_guild_b() {
    let scratch = Scratch::new();
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);
    let owner_b = actor(OWNER_B, ActorKind::GuildOwner);

    {
        let mut store = EpisodeStore::open(
            scratch.path(),
            policy(Some(vec![OWNER_A]), Some(vec![OWNER_B])),
        )
        .expect("store opens");
        append(
            &mut store,
            proposal_write(GUILD_A, "req_pa", "op_a", "sub_a"),
        );
        append(
            &mut store,
            proposal_write(GUILD_B, "req_pb", "op_b", "sub_b"),
        );

        // Guild A owner cannot approve Guild B's operation.
        let cross_b = approval_write(GUILD_B, "req_ab_bad", "op_b", owner_a.clone());
        assert_write_refused_all_gates(&mut store, &cross_b, OWNER_A, GUILD_B);

        // Guild B owner cannot approve Guild A's operation.
        let cross_a = approval_write(GUILD_A, "req_aa_bad", "op_a", owner_b.clone());
        assert_write_refused_all_gates(&mut store, &cross_a, OWNER_B, GUILD_A);

        // Authorized principals succeed in their respective guilds.
        append(
            &mut store,
            approval_write(GUILD_A, "req_aa_ok", "op_a", owner_a.clone()),
        );
        append(
            &mut store,
            approval_write(GUILD_B, "req_ab_ok", "op_b", owner_b.clone()),
        );
    }

    // Even when Guild B has no map of its own, OWNER_A is scoped to Guild A.
    let mut store =
        EpisodeStore::open(scratch.path(), policy(Some(vec![OWNER_A]), None)).expect("reopen");
    append(
        &mut store,
        proposal_write(GUILD_B, "req_pb2", "op_b2", "sub_b"),
    );
    let cross_unmapped = approval_write(GUILD_B, "req_ab2_bad", "op_b2", owner_a.clone());
    assert_write_refused_all_gates(&mut store, &cross_unmapped, OWNER_A, GUILD_B);
    append(
        &mut store,
        approval_write(GUILD_B, "req_ab2_ok", "op_b2", owner_b),
    );
}

/// Guild A's owner cannot resolve a memory edge in Guild B, while authorized
/// governance principals resolve edges in their own guild cleanly and
/// historical resolutions survive policy rotation on reopen.
#[test]
fn guild_a_owner_cannot_resolve_memory_edge_in_guild_b() {
    let scratch = Scratch::new();
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);
    let owner_b = actor(OWNER_B, ActorKind::GuildOwner);

    {
        let mut store = EpisodeStore::open(
            scratch.path(),
            policy(Some(vec![OWNER_A]), Some(vec![OWNER_B])),
        )
        .expect("store opens");
        let cand_a = append(&mut store, memory(GUILD_A, "req_ca", "op_ca", 11));
        let cand_b = append(&mut store, memory(GUILD_B, "req_cb", "op_cb", 12));
        let edge_a = append(
            &mut store,
            quarantine_write(GUILD_A, "req_qa", "op_qa", cand_a),
        );
        let edge_b = append(
            &mut store,
            quarantine_write(GUILD_B, "req_qb", "op_qb", cand_b),
        );

        // Guild A owner cannot resolve Guild B's quarantine edge.
        let cross_b = resolve_write(GUILD_B, "req_rb_bad", "op_rb_bad", edge_b, owner_a.clone());
        assert_write_refused_all_gates(&mut store, &cross_b, OWNER_A, GUILD_B);
        assert_eq!(
            store.memory_edge_open(GUILD_B, &edge_b).unwrap(),
            Some(true)
        );

        // Guild B owner cannot resolve Guild A's quarantine edge.
        let cross_a = resolve_write(GUILD_A, "req_ra_bad", "op_ra_bad", edge_a, owner_b.clone());
        assert_write_refused_all_gates(&mut store, &cross_a, OWNER_B, GUILD_A);
        assert_eq!(
            store.memory_edge_open(GUILD_A, &edge_a).unwrap(),
            Some(true)
        );

        // Authorized owners resolve their own guild's edges cleanly.
        append(
            &mut store,
            resolve_write(GUILD_A, "req_ra_ok", "op_ra_ok", edge_a, owner_a.clone()),
        );
        append(
            &mut store,
            resolve_write(GUILD_B, "req_rb_ok", "op_rb_ok", edge_b, owner_b.clone()),
        );
        assert_eq!(
            store.memory_edge_open(GUILD_A, &edge_a).unwrap(),
            Some(false)
        );
        assert_eq!(
            store.memory_edge_open(GUILD_B, &edge_b).unwrap(),
            Some(false)
        );
    }

    // Reopening under a rotated policy replays historical resolutions and
    // enforces store-wide scoping against Guild B even when Guild B has no map.
    let mut store =
        EpisodeStore::open(scratch.path(), policy(Some(vec![OWNER_A]), None)).expect("reopen");
    let cand_b2 = append(&mut store, memory(GUILD_B, "req_cb2", "op_cb2", 13));
    let edge_b2 = append(
        &mut store,
        quarantine_write(GUILD_B, "req_qb2", "op_qb2", cand_b2),
    );
    let cross_unmapped = resolve_write(GUILD_B, "req_rb2_bad", "op_rb2_bad", edge_b2, owner_a);
    assert_write_refused_all_gates(&mut store, &cross_unmapped, OWNER_A, GUILD_B);
    append(
        &mut store,
        resolve_write(GUILD_B, "req_rb2_ok", "op_rb2_ok", edge_b2, owner_b),
    );
}

/// Replay never reads the map: an approval and a `resolves` edge admitted
/// under one map still replay when the reopened map no longer names the
/// principal that wrote them, while that principal's new writes are refused.
#[test]
fn historical_approvals_and_resolutions_replay_after_the_map_drops_their_author() {
    let scratch = Scratch::new();
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);
    let (approval, edge, resolution) = {
        let mut store = EpisodeStore::open(scratch.path(), policy(Some(vec![OWNER_A]), None))
            .expect("store opens");
        append(
            &mut store,
            proposal_write(GUILD_A, "req_p", "op_p", "sub_a"),
        );
        let approval = append(
            &mut store,
            approval_write(GUILD_A, "req_a", "op_p", owner_a.clone()),
        );
        let candidate = append(&mut store, memory(GUILD_A, "req_c", "op_c", 21));
        let edge = append(
            &mut store,
            quarantine_write(GUILD_A, "req_q", "op_q", candidate),
        );
        let resolution = append(
            &mut store,
            resolve_write(GUILD_A, "req_r", "op_r", edge, owner_a.clone()),
        );
        (approval, edge, resolution)
    };

    let mut store = EpisodeStore::open(scratch.path(), policy(Some(vec![OWNER_B]), None))
        .expect("a rotated map does not block replay");
    for digest in [approval, resolution] {
        assert!(
            store
                .find_receipt(GUILD_A, &digest)
                .expect("valid guild")
                .is_some()
        );
    }
    assert_eq!(store.memory_edge_open(GUILD_A, &edge).unwrap(), Some(false));
    assert_eq!(
        store.memory_edge_resolution(GUILD_A, &edge).unwrap(),
        Some(resolution)
    );

    append(
        &mut store,
        proposal_write(GUILD_A, "req_p2", "op_p2", "sub_a"),
    );
    let refused = approval_write(GUILD_A, "req_a2", "op_p2", owner_a);
    assert_write_refused_all_gates(&mut store, &refused, OWNER_A, GUILD_A);
}

struct ScopedReadFixture {
    _scratch: Scratch,
    store: EpisodeStore,
    guild_cand: [u8; 32],
    guild_edge: [u8; 32],
    guild_res: [u8; 32],
    member_cand: [u8; 32],
    member_edge: [u8; 32],
    member_res: [u8; 32],
    own_proposal: [u8; 32],
    other_proposal: [u8; 32],
}

fn build_scoped_read_fixture() -> ScopedReadFixture {
    let scratch = Scratch::new();
    let mut store = EpisodeStore::open(
        scratch.path(),
        policy(Some(vec![OWNER_A, "member_a"]), None),
    )
    .expect("store opens");
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);
    let guild_cand = append(
        &mut store,
        memory_with_scope(GUILD_A, "req_g1", "op_g1", 31, false),
    );
    let guild_edge = append(
        &mut store,
        quarantine_write(GUILD_A, "req_g2", "op_g2", guild_cand),
    );
    let guild_res = append(
        &mut store,
        resolve_write(GUILD_A, "req_g3", "op_g3", guild_edge, owner_a.clone()),
    );
    let member_cand = append(
        &mut store,
        memory_with_scope(GUILD_A, "req_m1", "op_m1", 32, true),
    );
    let member_edge = append(
        &mut store,
        quarantine_write(GUILD_A, "req_m2", "op_m2", member_cand),
    );
    let member_res = append(
        &mut store,
        resolve_write(GUILD_A, "req_m3", "op_m3", member_edge, owner_a),
    );
    let own_proposal = append(
        &mut store,
        proposal_write(GUILD_A, "req_p1", "op_p1", "member_a"),
    );
    let other_proposal = append(
        &mut store,
        proposal_write(GUILD_A, "req_p2", "op_p2", "member_other"),
    );
    ScopedReadFixture {
        _scratch: scratch,
        store,
        guild_cand,
        guild_edge,
        guild_res,
        member_cand,
        member_edge,
        member_res,
        own_proposal,
        other_proposal,
    }
}

fn assert_all_scoped_reads_denied(
    store: &EpisodeStore,
    denied: &ActorRef,
    guild_ref: &str,
    scope: Option<MemberScope>,
    cand: &[u8; 32],
    open_edge: &[u8; 32],
    closed_edge: &[u8; 32],
) {
    let mut query = ConstitutionalQuery::new(guild_ref, 64);
    query.constraints.member_scope = scope;
    for err in [
        store.query_for(denied, &query).unwrap_err(),
        store
            .retrieve_for(denied, guild_ref, scope, 64)
            .unwrap_err(),
        store
            .find_receipt_for(denied, guild_ref, scope, cand)
            .unwrap_err(),
        store
            .signature_status_for(denied, guild_ref, scope, cand, |_| None)
            .unwrap_err(),
        store
            .memory_edge_state_for(denied, guild_ref, scope, cand)
            .unwrap_err(),
        store
            .memory_edge_open_for(denied, guild_ref, scope, open_edge)
            .unwrap_err(),
        store
            .memory_edge_resolution_for(denied, guild_ref, scope, closed_edge)
            .unwrap_err(),
    ] {
        assert_refusal(&err);
        assert_leaks_nothing(&err, &denied.principal_id, guild_ref);
    }
}

/// Unauthorized callers (including another guild's owner and unlisted
/// principals) cannot read records, receipts, signatures, or memory edges
/// from another guild through any `*_for` secondary read API.
#[test]
fn unauthorized_caller_cannot_read_other_guild_via_scoped_read_apis() {
    let scratch = Scratch::new();
    let mut store = EpisodeStore::open(
        scratch.path(),
        policy(Some(vec![OWNER_A]), Some(vec![OWNER_B])),
    )
    .expect("store opens");
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);
    let owner_b = actor(OWNER_B, ActorKind::GuildOwner);
    let stranger = actor("stranger", ActorKind::GuildOwner);
    let cand_b = append(
        &mut store,
        memory_with_scope(GUILD_B, "req_b1", "op_b1", 21, false),
    );
    let open_edge_b = append(
        &mut store,
        quarantine_write(GUILD_B, "req_b2", "op_b2", cand_b),
    );
    let cand_b2 = append(
        &mut store,
        memory_with_scope(GUILD_B, "req_b3", "op_b3", 22, false),
    );
    let closed_edge_b = append(
        &mut store,
        quarantine_write(GUILD_B, "req_b4", "op_b4", cand_b2),
    );
    let res_b = append(
        &mut store,
        resolve_write(GUILD_B, "req_b5", "op_b5", closed_edge_b, owner_b.clone()),
    );

    for denied in [&owner_a, &stranger] {
        assert_all_scoped_reads_denied(
            &store,
            denied,
            GUILD_B,
            None,
            &cand_b,
            &open_edge_b,
            &closed_edge_b,
        );
    }
    assert_refusal(
        &store
            .retrieve_for(&owner_b, "unserved_guild", None, 10)
            .unwrap_err(),
    );

    // Authorized Guild B owner succeeds on every secondary read API.
    let q = ConstitutionalQuery::new(GUILD_B, 64);
    assert_eq!(store.query_for(&owner_b, &q).unwrap().results.len(), 2);
    assert_eq!(
        store
            .retrieve_for(&owner_b, GUILD_B, None, 64)
            .unwrap()
            .len(),
        5
    );
    let found = store
        .find_receipt_for(&owner_b, GUILD_B, None, &cand_b)
        .unwrap()
        .expect("receipt present");
    assert_eq!(found.episode_digest, cand_b);
    let sig = store
        .signature_status_for(&owner_b, GUILD_B, None, &cand_b, |_| None)
        .unwrap();
    assert!(sig.is_some());
    let edge_state = store
        .memory_edge_state_for(&owner_b, GUILD_B, None, &cand_b)
        .unwrap()
        .expect("edge state");
    assert_eq!(edge_state.open_quarantine, Some(open_edge_b));
    assert_eq!(
        store
            .memory_edge_open_for(&owner_b, GUILD_B, None, &open_edge_b)
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        store
            .memory_edge_resolution_for(&owner_b, GUILD_B, None, &closed_edge_b)
            .unwrap(),
        Some(res_b)
    );
}

/// A `HumanSubject` is denied explicit `MemberScope::Member` access and
/// never sees member-scoped candidates, their edges, or another member's
/// lifecycle operations via any `*_for` read API.
#[test]
fn human_subject_cannot_read_member_scoped_records_via_scoped_read_apis() {
    let fx = build_scoped_read_fixture();
    let member_a = actor("member_a", ActorKind::HumanSubject);

    assert_all_scoped_reads_denied(
        &fx.store,
        &member_a,
        GUILD_A,
        Some(MemberScope::Member),
        &fx.member_cand,
        &fx.member_edge,
        &fx.member_edge,
    );

    let query_digests: Vec<[u8; 32]> = fx
        .store
        .query_for(&member_a, &ConstitutionalQuery::new(GUILD_A, 64))
        .expect("human subject query_for")
        .results
        .into_iter()
        .map(|item| item.episode_digest)
        .collect();
    assert_eq!(query_digests, vec![fx.guild_cand]);

    let receipts: Vec<[u8; 32]> = fx
        .store
        .retrieve_for(&member_a, GUILD_A, None, 64)
        .expect("retrieve_for")
        .into_iter()
        .map(|item| item.episode_digest)
        .collect();
    assert!(receipts.contains(&fx.guild_cand));
    assert!(receipts.contains(&fx.guild_edge));
    assert!(receipts.contains(&fx.guild_res));
    assert!(receipts.contains(&fx.own_proposal));
    assert!(!receipts.contains(&fx.member_cand));
    assert!(!receipts.contains(&fx.member_edge));
    assert!(!receipts.contains(&fx.member_res));
    assert!(!receipts.contains(&fx.other_proposal));

    assert_eq!(
        fx.store
            .find_receipt_for(&member_a, GUILD_A, None, &fx.member_cand)
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .find_receipt_for(&member_a, GUILD_A, None, &fx.other_proposal)
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .memory_edge_state_for(&member_a, GUILD_A, None, &fx.member_cand)
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .memory_edge_open_for(&member_a, GUILD_A, None, &fx.member_edge)
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .memory_edge_resolution_for(&member_a, GUILD_A, None, &fx.member_edge)
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .memory_edge_resolution_for(
                &member_a,
                GUILD_A,
                Some(MemberScope::Guild),
                &fx.guild_edge,
            )
            .unwrap(),
        Some(fx.guild_res)
    );
}

/// An authorized `GuildOwner` can read matching `MemberScope::Member` and
/// `MemberScope::Guild` partitions cleanly without cross-scope leakage.
#[test]
fn guild_owner_reads_matching_member_and_guild_scopes_cleanly() {
    let fx = build_scoped_read_fixture();
    let owner_a = actor(OWNER_A, ActorKind::GuildOwner);

    assert_eq!(
        fx.store
            .memory_edge_resolution_for(
                &owner_a,
                GUILD_A,
                Some(MemberScope::Member),
                &fx.member_edge,
            )
            .unwrap(),
        Some(fx.member_res)
    );
    assert_eq!(
        fx.store
            .memory_edge_resolution_for(
                &owner_a,
                GUILD_A,
                Some(MemberScope::Guild),
                &fx.member_edge,
            )
            .unwrap(),
        None
    );
    assert_eq!(
        fx.store
            .memory_edge_open_for(
                &owner_a,
                GUILD_A,
                Some(MemberScope::Member),
                &fx.member_edge,
            )
            .unwrap(),
        Some(false)
    );
    assert!(
        fx.store
            .memory_edge_state_for(
                &owner_a,
                GUILD_A,
                Some(MemberScope::Member),
                &fx.member_cand,
            )
            .unwrap()
            .is_some()
    );
    let mut member_query = ConstitutionalQuery::new(GUILD_A, 64);
    member_query.constraints.member_scope = Some(MemberScope::Member);
    let owner_member_query = fx.store.query_for(&owner_a, &member_query).unwrap();
    assert_eq!(owner_member_query.results.len(), 1);
    assert_eq!(owner_member_query.results[0].episode_digest, fx.member_cand);
}
