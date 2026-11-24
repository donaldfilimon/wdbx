//! Single-leader replication primitives.
//!
//! The leader holds a long-lived replication identity (Ed25519, `replication.key`, owner-only),
//! separate from its block-signing keys. Every streamed frame batch carries an [`Attestation`]
//! signed by that identity over the batch's exact bytes and the resulting head, so a replica that
//! pins the leader's replication public key authenticates every record byte-for-byte, including
//! record kinds that carry no signature of their own and the timestamps the hash chain omits.
//! The leader's block-key registry is shipped once as a [`SignedRegistry`]; later key changes
//! arrive as `KeyEvent` records in the stream. Block validity is not re-judged here: replicas
//! store the leader's history byte-identically and `verify()` reports it exactly as the leader's
//! would (integrity is not truth). DEKs and blobs are never shipped.

use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
use crate::crypto::{KeyRecord, NodeSigner, verify_digest_signature};
use crate::error::{Result, WdbxError};
use crate::fsutil::{ensure_private, write_atomic_private};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const ATTEST_DOMAIN: &[u8] = b"wdbx-repl-attest-v1";
const REGISTRY_DOMAIN: &[u8] = b"wdbx-repl-registry-v1";
/// Most records the leader sends in one frame batch.
pub const MAX_FRAMES_PER_BATCH: usize = 512;
/// Byte budget per batch beyond its first frame (keeps messages well under gRPC limits).
pub const MAX_BATCH_BYTES: usize = 1024 * 1024;
/// Decode limit clients set so a single oversized record still fits in one message.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

/// The leader's replication signing identity.
pub struct ReplicationIdentity {
    signer: NodeSigner,
}

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    v: u8,
    secret: [u8; 32],
}

impl ReplicationIdentity {
    /// Loads `<dir>/replication.key`, creating it (owner-only) on first use.
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        let path = dir.join("replication.key");
        if path.exists() {
            ensure_private(&path)?;
            let f: IdentityFile = from_canonical_bytes(&std::fs::read(&path)?)?;
            return Ok(Self {
                signer: NodeSigner::from_secret(f.secret),
            });
        }
        let signer = NodeSigner::generate();
        let f = IdentityFile {
            v: 1,
            secret: signer.secret_bytes(),
        };
        write_atomic_private(&path, &to_canonical_bytes(&f)?)?;
        Ok(Self { signer })
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signer.verifying_key_bytes()
    }

    pub fn attest(&self, frames: &[Vec<u8>], seq: u64, head_hash: [u8; 32]) -> Attestation {
        let frames_digest = frames_digest(frames);
        let sig = self
            .signer
            .sign_digest(&attest_digest(seq, &head_hash, &frames_digest))
            .to_vec();
        Attestation {
            seq,
            head_hash,
            frames_digest,
            sig,
        }
    }

    pub fn sign_registry(&self, records: Vec<KeyRecord>) -> Result<SignedRegistry> {
        let digest = registry_digest(&records)?;
        Ok(SignedRegistry {
            records,
            sig: self.signer.sign_digest(&digest).to_vec(),
        })
    }
}

/// The leader's statement that `frames` (exact bytes) bring the log to `seq` / `head_hash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attestation {
    pub seq: u64,
    pub head_hash: [u8; 32],
    pub frames_digest: [u8; 32],
    pub sig: Vec<u8>,
}

impl Attestation {
    pub fn verify(&self, pinned: &[u8; 32], frames: &[Vec<u8>]) -> Result<()> {
        if frames_digest(frames) != self.frames_digest {
            return Err(WdbxError::ReplicationRejected {
                seq: self.seq,
                detail: "frame bytes do not match the leader's attestation".into(),
            });
        }
        let sig: [u8; 64] =
            self.sig
                .as_slice()
                .try_into()
                .map_err(|_| WdbxError::ReplicationRejected {
                    seq: self.seq,
                    detail: "malformed attestation signature".into(),
                })?;
        verify_digest_signature(
            pinned,
            &attest_digest(self.seq, &self.head_hash, &self.frames_digest),
            &sig,
        )
        .map_err(|_| WdbxError::ReplicationRejected {
            seq: self.seq,
            detail: "attestation not signed by the pinned leader key".into(),
        })
    }
}

/// The leader's block-key registry, signed by its replication identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedRegistry {
    pub records: Vec<KeyRecord>,
    pub sig: Vec<u8>,
}

impl SignedRegistry {
    pub fn verify(&self, pinned: &[u8; 32]) -> Result<()> {
        let sig: [u8; 64] = self
            .sig
            .as_slice()
            .try_into()
            .map_err(|_| WdbxError::KeyError("malformed registry signature".into()))?;
        verify_digest_signature(pinned, &registry_digest(&self.records)?, &sig).map_err(|_| {
            WdbxError::KeyError("key registry not signed by the pinned leader key".into())
        })
    }
}

/// Replica-side pin, persisted as `replica.cbor` so a restarted replica cannot be re-pointed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaConfig {
    pub v: u8,
    pub leader_pubkey: [u8; 32],
}

impl ReplicaConfig {
    /// The pin stored in `dir`, or `None` when `dir` is not a replica's store.
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join("replica.cbor");
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(from_canonical_bytes(&std::fs::read(&path)?)?))
    }

    pub fn load_or_pin(dir: &Path, leader_pubkey: [u8; 32]) -> Result<Self> {
        if let Some(cfg) = Self::load(dir)? {
            if cfg.leader_pubkey != leader_pubkey {
                return Err(WdbxError::KeyError(format!(
                    "replica is pinned to leader key {}, not {}",
                    hex::encode(cfg.leader_pubkey),
                    hex::encode(leader_pubkey)
                )));
            }
            return Ok(cfg);
        }
        let cfg = ReplicaConfig {
            v: 1,
            leader_pubkey,
        };
        write_atomic_private(&dir.join("replica.cbor"), &to_canonical_bytes(&cfg)?)?;
        Ok(cfg)
    }
}

fn frames_digest(frames: &[Vec<u8>]) -> [u8; 32] {
    let mut h = Sha256::new();
    for f in frames {
        h.update((f.len() as u64).to_le_bytes());
        h.update(f);
    }
    h.finalize().into()
}

fn attest_digest(seq: u64, head_hash: &[u8; 32], frames_digest: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(ATTEST_DOMAIN);
    h.update(seq.to_le_bytes());
    h.update(head_hash);
    h.update(frames_digest);
    h.finalize().into()
}

fn registry_digest(records: &[KeyRecord]) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(REGISTRY_DOMAIN);
    h.update(to_canonical_bytes(&records)?);
    Ok(h.finalize().into())
}
