//! Opt-in recovery for a single owner and scope. No raw importer escapes.

use super::{
    FederationError, FederationImporter, ForeignRecord, ImportOutcome, PeerDirectory, PeerIdentity,
    TrustStore,
};
use crate::v3::federation::{
    ExportBundle, RestorePoint, identity::bounded_identifier, sidecar::prepare_directory,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Why an isolated restore cannot supply a current view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RestoreError {
    /// The host has no independently current owner position.
    #[error("federation_restore_owner_unavailable")]
    OwnerUnavailable,
    /// A different peer, organization, destination or scope was provided.
    #[error("federation_restore_binding_mismatch")]
    BindingMismatch,
    /// The owner, checkpoint, deletions or durable record projection disagree.
    #[error("federation_restore_incomplete")]
    Incomplete,
    /// The existing federation checks refused this operation.
    #[error(transparent)]
    Federation(#[from] FederationError),
}

/// Isolated single-writer namespace. This handle provides no raw serve path.
/// The trusted host supplies current enrollment and grants on each operation.
pub struct RecoveringImporter {
    directory: PathBuf,
    local: PeerIdentity,
    owner: PeerIdentity,
    scope: String,
}

/// Borrowed projection of the authenticated owner's current bundle.
/// Records absent from that bundle are withheld, even if present on disk.
/// End the borrow before changing trust, importing or advancing the origin.
#[derive(Debug)]
pub struct ReconciledView<'a> {
    records: BTreeMap<[u8; 32], &'a ForeignRecord>,
}

impl ReconciledView<'_> {
    /// One active record within this view's fixed origin and scope.
    #[must_use]
    pub fn served_record(&self, digest: &[u8; 32]) -> Option<&ForeignRecord> {
        self.records.get(digest).copied()
    }

    /// All active records within the bound projection in stable digest order.
    #[must_use]
    pub fn served_records(&self) -> Vec<&ForeignRecord> {
        self.records.values().copied().collect()
    }
}

impl FederationImporter {
    /// Select isolation before opening a backup. Use one writer and one host
    /// per directory. The host must not open a parallel raw serving handle.
    ///
    /// The expected owner comes from host configuration, never from restored
    /// data. Opening does not authorize a read or import.
    pub fn open_recovering(
        directory: impl AsRef<Path>,
        local: PeerIdentity,
        owner: PeerIdentity,
        scope: &str,
    ) -> Result<RecoveringImporter, FederationError> {
        if !bounded_identifier(scope) {
            return Err(FederationError::InvalidInput);
        }
        Ok(RecoveringImporter {
            directory: prepare_directory(directory.as_ref())?,
            local,
            owner,
            scope: scope.to_owned(),
        })
    }
}

impl RecoveringImporter {
    // Reopen on each operation. An interrupted or failed publication must
    // never authorize a read using in-memory progress ahead of durable state.
    fn load(
        &self,
        peers: &PeerDirectory,
        trusts: &TrustStore,
        bundle: &ExportBundle,
    ) -> Result<FederationImporter, RestoreError> {
        let peer = peers
            .get(self.owner.peer())
            .ok_or(FederationError::UnknownPeer)?;
        if peer != &self.owner
            || bundle.manifest.exporter != *self.owner.peer()
            || bundle.manifest.origin != *self.owner.organization()
            || bundle.manifest.scope != self.scope
        {
            return Err(RestoreError::BindingMismatch);
        }
        Ok(FederationImporter::open(
            &self.directory,
            self.local.clone(),
            peers.clone(),
            trusts.clone(),
        )?)
    }

    /// Apply or resume one bundle through normal federation import.
    pub fn import(
        &mut self,
        peers: &PeerDirectory,
        trusts: &TrustStore,
        bundle: &ExportBundle,
    ) -> Result<ImportOutcome, RestoreError> {
        self.import_limited(peers, trusts, bundle, usize::MAX)
    }

    /// Apply at most the requested number of new records. Partial progress
    /// never grants a read of the partially imported bundle.
    pub fn import_limited(
        &mut self,
        peers: &PeerDirectory,
        trusts: &TrustStore,
        bundle: &ExportBundle,
        max_records: usize,
    ) -> Result<ImportOutcome, RestoreError> {
        Ok(self
            .load(peers, trusts, bundle)?
            .import_limited(bundle, max_records)?)
    }

    /// Check current grants, the exact completed checkpoint and the owner's
    /// full deletion list. Only records independently present in the current
    /// bundle and matching the reopened ledger may appear in the result.
    ///
    /// Supply a fresh position from the live owner for each read operation.
    /// Missing owner evidence leaves the restore unavailable.
    pub fn reconciled_view<'a>(
        &'a self,
        peers: &'a PeerDirectory,
        trusts: &'a TrustStore,
        position: Option<&'a RestorePoint<'a>>,
    ) -> Result<ReconciledView<'a>, RestoreError> {
        let position = position.ok_or(RestoreError::OwnerUnavailable)?;
        if position.owner != &self.owner || position.destination != &self.local {
            return Err(RestoreError::BindingMismatch);
        }
        let bundle = position.bundle;
        let importer = self.load(peers, trusts, bundle)?;
        let digest = importer.validate_bundle(bundle)?;
        let origin = self.owner.organization();
        let checkpoint = bundle.manifest.checkpoint;
        let watermark = bundle.manifest.deletion_watermark;
        let completed = importer.state.checkpoint_entry(origin, checkpoint);
        if importer.highest_checkpoint(origin) != checkpoint
            || !completed.is_some_and(|entry| !entry.conflicted && entry.bundle_digest == digest)
            || importer.applied_deletion_watermark(origin) != watermark
            || importer.foreign.watermark(origin) != watermark
            || importer
                .foreign
                .records_in_scope(&self.scope)
                .iter()
                .any(|stored| stored.record.origin == *origin && stored.checkpoint > checkpoint)
            || bundle.manifest.deletions.iter().any(|deletion| {
                !importer
                    .foreign
                    .is_forgotten(origin, &deletion.episode_digest)
            })
        {
            return Err(RestoreError::Incomplete);
        }

        let mut records = BTreeMap::new();
        for record in &bundle.records {
            let id = &record.episode_digest;
            let stored = importer
                .foreign
                .get(origin, id)
                .ok_or(RestoreError::Incomplete)?;
            if &stored.record != record || importer.state.is_conflicted(origin, stored.checkpoint) {
                return Err(RestoreError::Incomplete);
            }
            if !importer.foreign.is_forgotten(origin, id) {
                records.insert(*id, record);
            }
        }
        Ok(ReconciledView { records })
    }
}
