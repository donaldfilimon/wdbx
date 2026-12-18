//! Un-scoped memory-edge reads (internal/trusted-host paths).
//!
//! Scoped callers use the `*_for` counterparts in `scoped_read`.

use super::super::types::{EpisodeEvent, MemoryEdgeKind, MemoryEdgeState, OpenContradiction};
use super::{EpisodeStore, EpisodeStoreError, bounded_identifier};

impl EpisodeStore {
    /// Report the open memory-edge state of one admitted memory candidate.
    ///
    /// `Ok(None)` means the digest is not a memory candidate admitted in this
    /// guild. Quarantine and contradiction never hide a record; this read is
    /// how a retrieval layer learns about them.
    ///
    /// This is the internal/trusted-host path and does not authenticate a
    /// caller. Scoped callers should use [`Self::memory_edge_state_for`].
    pub fn memory_edge_state(
        &self,
        guild_ref: &str,
        candidate_digest: &[u8; 32],
    ) -> Result<Option<MemoryEdgeState>, EpisodeStoreError> {
        if !bounded_identifier(guild_ref, 128) {
            return Err(EpisodeStoreError::InvalidInput);
        }
        let Some(memories) = self.state.memories.get(guild_ref) else {
            return Ok(None);
        };
        if !memories.admitted.contains_key(candidate_digest) {
            return Ok(None);
        }
        let mut open_contradictions: Vec<OpenContradiction> = memories
            .contradictions
            .iter()
            .filter_map(|(&(low, high), &edge)| {
                if low == *candidate_digest {
                    Some(OpenContradiction {
                        counterpart: high,
                        edge,
                    })
                } else if high == *candidate_digest {
                    Some(OpenContradiction {
                        counterpart: low,
                        edge,
                    })
                } else {
                    None
                }
            })
            .collect();
        open_contradictions.sort_by_key(|item| item.counterpart);
        Ok(Some(MemoryEdgeState {
            forgotten: memories.forgotten.contains(candidate_digest),
            open_quarantine: memories.quarantined.get(candidate_digest).copied(),
            open_contradictions,
        }))
    }

    /// Report whether a `quarantines`/`contradicts` edge episode is still open.
    ///
    /// `Ok(None)` means the digest is not such an edge in this guild,
    /// `Some(true)` that it is open, and `Some(false)` that a `resolves` edge
    /// has closed it.
    ///
    /// This is the internal/trusted-host path and does not authenticate a
    /// caller. Scoped callers should use [`Self::memory_edge_open_for`].
    pub fn memory_edge_open(
        &self,
        guild_ref: &str,
        edge_digest: &[u8; 32],
    ) -> Result<Option<bool>, EpisodeStoreError> {
        if !bounded_identifier(guild_ref, 128) {
            return Err(EpisodeStoreError::InvalidInput);
        }
        if self
            .state
            .memories
            .get(guild_ref)
            .is_some_and(|memories| memories.open_edges.contains_key(edge_digest))
        {
            return Ok(Some(true));
        }
        let closable = self.records.iter().any(|record| {
            record.guild_ref == guild_ref
                && record.episode_digest == *edge_digest
                && matches!(
                    &record.event,
                    EpisodeEvent::MemoryEdge { edge, .. } if edge.kind != MemoryEdgeKind::Resolves
                )
        });
        Ok(closable.then_some(false))
    }

    /// Return the canonical resolution digest for a quarantine or contradiction.
    ///
    /// `Ok(None)` means the edge is open, unknown, belongs to another guild, or
    /// is not closable. Each edge can be resolved only once; later edges on the
    /// same candidate have their own resolution. Records are validated on
    /// append and replay, so this query preserves the relationship after reopen.
    ///
    /// This is the internal/trusted-host path and does not authenticate a
    /// caller. Scoped callers should use [`Self::memory_edge_resolution_for`].
    pub fn memory_edge_resolution(
        &self,
        guild_ref: &str,
        edge_digest: &[u8; 32],
    ) -> Result<Option<[u8; 32]>, EpisodeStoreError> {
        if !bounded_identifier(guild_ref, 128) {
            return Err(EpisodeStoreError::InvalidInput);
        }
        Ok(self.records.iter().find_map(|record| {
            if record.guild_ref != guild_ref {
                return None;
            }
            match &record.event {
                EpisodeEvent::MemoryEdge { edge, .. }
                    if edge.kind == MemoryEdgeKind::Resolves && edge.target == *edge_digest =>
                {
                    Some(record.episode_digest)
                }
                _ => None,
            }
        }))
    }
}
