//! Caller-authenticated secondary reads (`*_for`).
//!
//! Each method authorizes the caller for the guild and member scope through
//! `authorize_read` before it inspects any record, receipt, or edge state.
//! Records outside the caller's effective scope are reported exactly as if
//! they were absent, so these paths are not an existence oracle across
//! scopes. The un-scoped counterparts remain internal/trusted-host paths.

use super::super::signing::{SignatureStatus, SignerKeyId, check_signature};
use super::super::types::{
    ActorKind, ActorRef, EpisodeEvent, EpisodeReceipt, MemoryEdge, MemoryEdgeKind, MemoryEdgeState,
};
use super::query::MemberScope;
use super::{EpisodeStore, EpisodeStoreError, MAX_RECEIPTS, OpenEdge, StoredRecord, receipt};

impl EpisodeStore {
    /// Return at most 2,048 sanitized receipts visible to an authenticated caller
    /// for one guild and member scope, in ledger order.
    ///
    /// Verifies guild and member-scope authorization before reading any record.
    /// Fails closed on unauthorized callers or cross-guild reads.
    pub fn retrieve_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        limit: usize,
    ) -> Result<Vec<EpisodeReceipt>, EpisodeStoreError> {
        if !(1..=MAX_RECEIPTS).contains(&limit) {
            return Err(EpisodeStoreError::InvalidInput);
        }
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        Ok(self
            .records
            .iter()
            .filter(|record| {
                record.guild_ref == guild_ref
                    && self.record_visible_to(caller, effective_scope, record)
            })
            .take(limit)
            .map(receipt)
            .collect())
    }

    /// Find the receipt for one commitment visible to an authenticated caller
    /// in a guild and member scope.
    ///
    /// Verifies guild and member-scope authorization before scanning records.
    /// Records outside the caller's authorized scope return `Ok(None)` so this
    /// path cannot act as an existence oracle across scopes.
    pub fn find_receipt_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        episode_digest: &[u8; 32],
    ) -> Result<Option<EpisodeReceipt>, EpisodeStoreError> {
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        Ok(self
            .records
            .iter()
            .find(|record| {
                record.guild_ref == guild_ref
                    && record.episode_digest == *episode_digest
                    && self.record_visible_to(caller, effective_scope, record)
            })
            .map(receipt))
    }

    /// Report the signature state of one appended episode visible to an
    /// authenticated caller in a guild and member scope.
    ///
    /// Verifies guild and member-scope authorization before inspecting records.
    pub fn signature_status_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        episode_digest: &[u8; 32],
        resolve: impl Fn(&SignerKeyId) -> Option<ed25519_dalek::VerifyingKey>,
    ) -> Result<Option<SignatureStatus>, EpisodeStoreError> {
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        Ok(self
            .records
            .iter()
            .find(|record| {
                record.guild_ref == guild_ref
                    && record.episode_digest == *episode_digest
                    && self.record_visible_to(caller, effective_scope, record)
            })
            .map(|record| {
                check_signature(&record.episode_digest, record.signature.as_ref(), &resolve)
            }))
    }

    /// Report the open memory-edge state of one admitted memory candidate
    /// visible to an authenticated caller in a guild and member scope.
    ///
    /// Verifies guild and member-scope authorization before inspecting state.
    /// Candidates outside the caller's authorized scope return `Ok(None)`.
    pub fn memory_edge_state_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        candidate_digest: &[u8; 32],
    ) -> Result<Option<MemoryEdgeState>, EpisodeStoreError> {
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        let Some(member_scoped) = self
            .state
            .memories
            .get(guild_ref)
            .and_then(|memories| memories.admitted.get(candidate_digest).copied())
        else {
            return Ok(None);
        };
        if !scope_permits(effective_scope, member_scoped) {
            return Ok(None);
        }
        self.memory_edge_state(guild_ref, candidate_digest)
    }

    /// Report whether a `quarantines`/`contradicts` edge episode visible to an
    /// authenticated caller in a guild and member scope is still open.
    ///
    /// Verifies guild and member-scope authorization before inspecting edges.
    /// Edges naming candidates outside the caller's authorized scope return
    /// `Ok(None)`.
    pub fn memory_edge_open_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        edge_digest: &[u8; 32],
    ) -> Result<Option<bool>, EpisodeStoreError> {
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        let Some(member_scoped) = self.edge_digest_member_scoped(guild_ref, edge_digest) else {
            return Ok(None);
        };
        if !scope_permits(effective_scope, member_scoped) {
            return Ok(None);
        }
        self.memory_edge_open(guild_ref, edge_digest)
    }

    /// Return the canonical resolution digest for a quarantine or contradiction
    /// visible to an authenticated caller in a guild and member scope.
    ///
    /// Verifies guild and member-scope authorization before inspecting edges.
    /// Edges naming candidates outside the caller's authorized scope return
    /// `Ok(None)`.
    pub fn memory_edge_resolution_for(
        &self,
        caller: &ActorRef,
        guild_ref: &str,
        member_scope: Option<MemberScope>,
        edge_digest: &[u8; 32],
    ) -> Result<Option<[u8; 32]>, EpisodeStoreError> {
        let effective_scope = self.authorize_read(caller, guild_ref, member_scope)?;
        let Some(member_scoped) = self.edge_digest_member_scoped(guild_ref, edge_digest) else {
            return Ok(None);
        };
        if !scope_permits(effective_scope, member_scoped) {
            return Ok(None);
        }
        self.memory_edge_resolution(guild_ref, edge_digest)
    }

    /// Whether one record in an already-authorized guild is visible under the
    /// caller's class and effective member scope.
    fn record_visible_to(
        &self,
        caller: &ActorRef,
        effective_scope: Option<MemberScope>,
        record: &StoredRecord,
    ) -> bool {
        match &record.event {
            EpisodeEvent::MemoryCandidate { candidate, .. } => {
                let member_scoped = self
                    .state
                    .memories
                    .get(&record.guild_ref)
                    .and_then(|memories| memories.admitted.get(&record.episode_digest).copied())
                    .unwrap_or(candidate.member_scoped);
                scope_permits(effective_scope, member_scoped)
            }
            EpisodeEvent::MemoryEdge { edge, .. } => {
                // Fail closed: an edge whose target candidate scope cannot be
                // resolved is treated as member-scoped so it never leaks into a
                // guild-only read.
                let member_scoped = self
                    .edge_member_scoped(&record.guild_ref, edge)
                    .unwrap_or(true);
                scope_permits(effective_scope, member_scoped)
            }
            EpisodeEvent::Proposal { .. }
            | EpisodeEvent::Approval { .. }
            | EpisodeEvent::Execution { .. }
            | EpisodeEvent::Compensation { .. }
            | EpisodeEvent::Terminal { .. } => {
                if effective_scope == Some(MemberScope::Member) {
                    return false;
                }
                if caller.kind == ActorKind::HumanSubject {
                    return self.state.operations.get(&record.operation_id).is_some_and(
                        |operation| {
                            operation.requested_by.principal_id == caller.principal_id
                                || operation.approved_by.as_ref().is_some_and(|approver| {
                                    approver.principal_id == caller.principal_id
                                })
                        },
                    );
                }
                true
            }
        }
    }

    /// Resolve the `member_scoped` bit of the candidate(s) named by an edge.
    fn edge_member_scoped(&self, guild_ref: &str, edge: &MemoryEdge) -> Option<bool> {
        let memories = self.state.memories.get(guild_ref)?;
        match edge.kind {
            MemoryEdgeKind::Quarantines | MemoryEdgeKind::Contradicts => {
                memories.admitted.get(&edge.target).copied()
            }
            MemoryEdgeKind::Resolves => self.edge_digest_member_scoped(guild_ref, &edge.target),
        }
    }

    /// Resolve the `member_scoped` bit of the candidate(s) named by a
    /// `Quarantines`/`Contradicts` edge digest in `guild_ref`.
    fn edge_digest_member_scoped(&self, guild_ref: &str, edge_digest: &[u8; 32]) -> Option<bool> {
        let memories = self.state.memories.get(guild_ref)?;
        if let Some(open) = memories.open_edges.get(edge_digest) {
            let candidate_digest = match open {
                OpenEdge::Quarantine(target) | OpenEdge::Contradiction(target, _) => target,
            };
            return memories.admitted.get(candidate_digest).copied();
        }
        self.records.iter().find_map(|record| {
            if record.guild_ref != guild_ref || record.episode_digest != *edge_digest {
                return None;
            }
            match &record.event {
                EpisodeEvent::MemoryEdge { edge, .. } if edge.kind != MemoryEdgeKind::Resolves => {
                    memories.admitted.get(&edge.target).copied()
                }
                _ => None,
            }
        })
    }
}

const fn scope_permits(effective_scope: Option<MemberScope>, member_scoped: bool) -> bool {
    match effective_scope {
        None => true,
        Some(MemberScope::Member) => member_scoped,
        Some(MemberScope::Guild) => !member_scoped,
    }
}
