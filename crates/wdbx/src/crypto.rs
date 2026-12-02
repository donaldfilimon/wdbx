//! Cryptographic identity, Ed25519 commitments, key registry, and envelope erasure.

use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
use crate::error::{Result, WdbxError};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyStatus {
    Active,
    Rotated,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRecord {
    pub key_id: String,
    pub public_key: [u8; 32],
    pub status: KeyStatus,
    pub valid_from_ms: i64,
    pub valid_until_ms: Option<i64>,
    pub revoked_at_ms: Option<i64>,
    pub compromised: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedKeyStore {
    active_key_id: String,
    active_secret: [u8; 32],
    keys: BTreeMap<String, KeyRecord>,
}

#[derive(Debug, Clone)]
pub struct NodeSigner {
    pub key_id: String,
    signing_key: SigningKey,
}

impl NodeSigner {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        rand::fill(&mut seed);
        Self::from_secret(seed)
    }

    pub fn from_secret(seed: [u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(&seed);
        let vk = signing_key.verifying_key();
        let key_id = compute_key_id(&vk.to_bytes());
        Self {
            key_id,
            signing_key,
        }
    }

    pub fn verifying_key_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    pub fn sign_digest(&self, digest: &[u8; 32]) -> [u8; 64] {
        self.signing_key.sign(digest).to_bytes()
    }
}

pub fn compute_key_id(public_key: &[u8; 32]) -> String {
    let hash = Sha256::digest(public_key);
    hex::encode(&hash[..8])
}

pub fn verify_digest_signature(
    public_key: &[u8; 32],
    digest: &[u8; 32],
    sig_bytes: &[u8; 64],
) -> Result<()> {
    let vk = VerifyingKey::from_bytes(public_key)
        .map_err(|e| WdbxError::Crypto(format!("invalid public key: {e}")))?;
    let sig = Signature::from_bytes(sig_bytes);
    vk.verify(digest, &sig)
        .map_err(|e| WdbxError::Crypto(format!("signature verification failed: {e}")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyCheckOutcome {
    Valid,
    UnknownKey,
    Compromised,
    RevokedAtTime,
    OutsideValidityWindow,
}

#[derive(Debug, Clone)]
pub struct KeyRegistry {
    active: NodeSigner,
    records: BTreeMap<String, KeyRecord>,
}

impl KeyRegistry {
    pub fn in_memory_ephemeral() -> Self {
        let signer = NodeSigner::generate();
        let rec = KeyRecord {
            key_id: signer.key_id.clone(),
            public_key: signer.verifying_key_bytes(),
            status: KeyStatus::Active,
            valid_from_ms: 0,
            valid_until_ms: None,
            revoked_at_ms: None,
            compromised: false,
            reason: None,
        };
        let mut records = BTreeMap::new();
        records.insert(signer.key_id.clone(), rec);
        Self {
            active: signer,
            records,
        }
    }

    pub fn load_or_create(path: &Path, _now_ms: i64) -> Result<Self> {
        if path.exists() {
            Self::load_existing(path)
        } else {
            let reg = Self::in_memory_ephemeral();
            reg.save(path)?;
            Ok(reg)
        }
    }

    /// Load a private key store already on disk without creating or modifying it.
    pub fn load_existing(path: &Path) -> Result<Self> {
        crate::fsutil::ensure_private(path)?;
        let bytes = fs::read(path)?;
        let persisted: PersistedKeyStore = from_canonical_bytes(&bytes)?;
        let active = NodeSigner::from_secret(persisted.active_secret);
        if active.key_id != persisted.active_key_id {
            return Err(WdbxError::KeyError(
                "active key_id mismatch in key store".into(),
            ));
        }
        Ok(Self {
            active,
            records: persisted.keys,
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let persisted = PersistedKeyStore {
            active_key_id: self.active.key_id.clone(),
            active_secret: self.active.secret_bytes(),
            keys: self.records.clone(),
        };
        let bytes = to_canonical_bytes(&persisted)?;
        crate::fsutil::write_atomic_private(path, &bytes)
    }

    pub fn active_signer(&self) -> &NodeSigner {
        &self.active
    }

    pub fn get(&self, key_id: &str) -> Option<&KeyRecord> {
        self.records.get(key_id)
    }

    pub fn list(&self) -> Vec<&KeyRecord> {
        self.records.values().collect()
    }

    pub fn register_external_key(&mut self, record: KeyRecord) {
        self.records.insert(record.key_id.clone(), record);
    }

    pub fn rotate(&mut self, now_ms: i64, reason: Option<String>) -> KeyRecord {
        if let Some(old) = self.records.get_mut(&self.active.key_id) {
            // Revocation is one-way: a revoked key that is rotated out stays revoked, with its
            // revocation time and reason; only its signing window is closed.
            if old.status != KeyStatus::Revoked {
                old.status = KeyStatus::Rotated;
                old.reason = reason;
            }
            old.valid_until_ms = Some(old.valid_until_ms.map_or(now_ms, |u| u.min(now_ms)));
        }
        let next = NodeSigner::generate();
        let rec = KeyRecord {
            key_id: next.key_id.clone(),
            public_key: next.verifying_key_bytes(),
            status: KeyStatus::Active,
            valid_from_ms: now_ms,
            valid_until_ms: None,
            revoked_at_ms: None,
            compromised: false,
            reason: None,
        };
        self.records.insert(next.key_id.clone(), rec.clone());
        self.active = next;
        rec
    }

    pub fn revoke(
        &mut self,
        key_id: &str,
        now_ms: i64,
        compromised: bool,
        reason: String,
    ) -> Result<()> {
        let rec = self
            .records
            .get_mut(key_id)
            .ok_or_else(|| WdbxError::KeyError(format!("unknown key_id {key_id}")))?;
        // Revocation only ever tightens: the earliest revocation time wins and `compromised`
        // stays set once any revocation reported it.
        rec.status = KeyStatus::Revoked;
        rec.revoked_at_ms = Some(rec.revoked_at_ms.map_or(now_ms, |t| t.min(now_ms)));
        rec.compromised |= compromised;
        rec.reason = Some(reason);
        Ok(())
    }

    pub fn check_key_at(&self, key_id: &str, created_at_ms: i64) -> KeyCheckOutcome {
        let Some(rec) = self.records.get(key_id) else {
            return KeyCheckOutcome::UnknownKey;
        };
        if rec.compromised {
            return KeyCheckOutcome::Compromised;
        }
        if created_at_ms < rec.valid_from_ms {
            return KeyCheckOutcome::OutsideValidityWindow;
        }
        if let Some(until) = rec.valid_until_ms
            && created_at_ms > until
        {
            return KeyCheckOutcome::OutsideValidityWindow;
        }
        if rec.status == KeyStatus::Revoked
            && let Some(rev_ms) = rec.revoked_at_ms
            && created_at_ms >= rev_ms
        {
            return KeyCheckOutcome::RevokedAtTime;
        }
        KeyCheckOutcome::Valid
    }

    pub fn verify_block_signature(
        &self,
        key_id: &str,
        created_at_ms: i64,
        digest: &[u8; 32],
        signature: &[u8; 64],
    ) -> Result<()> {
        match self.check_key_at(key_id, created_at_ms) {
            KeyCheckOutcome::Valid => {}
            other => {
                return Err(WdbxError::KeyError(format!(
                    "key {key_id} invalid for timestamp {created_at_ms}: {other:?}"
                )));
            }
        }
        let rec = &self.records[key_id];
        verify_digest_signature(&rec.public_key, digest, signature)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealedPayload {
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
}

/// Encrypts sensitive payload bytes with an ephemeral 256-bit key so cryptographic erasure
/// can later destroy the key while preserving a verifiable tombstone block.
pub fn encrypt_with_new_key(plaintext: &[u8]) -> Result<([u8; 32], SealedPayload)> {
    let mut raw_key = [0u8; 32];
    let mut raw_nonce = [0u8; 12];
    rand::fill(&mut raw_key);
    rand::fill(&mut raw_nonce);

    let key = Key::from(raw_key);
    let cipher = ChaCha20Poly1305::new(&key);
    let nonce = Nonce::from(raw_nonce);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|e| WdbxError::Crypto(format!("encrypt failed: {e}")))?;
    Ok((
        raw_key,
        SealedPayload {
            nonce: raw_nonce,
            ciphertext,
        },
    ))
}

pub fn decrypt_with_key(raw_key: &[u8; 32], sealed: &SealedPayload) -> Result<Vec<u8>> {
    let key = Key::from(*raw_key);
    let cipher = ChaCha20Poly1305::new(&key);
    let nonce = Nonce::from(sealed.nonce);
    cipher
        .decrypt(&nonce, sealed.ciphertext.as_slice())
        .map_err(|e| WdbxError::Crypto(format!("decrypt failed: {e}")))
}
