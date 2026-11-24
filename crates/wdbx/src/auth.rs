//! Client authentication for `wdbxd` over TCP: per-request Ed25519 tokens.
//!
//! A client holds an Ed25519 key (`ClientKey`, an owner-only file). For every request it mints a
//! short-lived token over `(key_id, issued, expiry, nonce, audience)`; the server accepts it only
//! if the key is listed in `authorized_keys.cbor`, the signature verifies, the token is inside its
//! validity window (bounded TTL, bounded clock skew) and the nonce has not been seen before. Fresh
//! per-request nonces make a captured token useless for replay. This is transport authorization;
//! it never changes durable block bytes.

use crate::cbor::{from_canonical_bytes, to_canonical_bytes};
use crate::crypto::{NodeSigner, compute_key_id, verify_digest_signature};
use crate::error::{Result, WdbxError};
use crate::fsutil::{ensure_private, write_atomic_private};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub const TOKEN_AUDIENCE: &str = "wdbxd";
/// Longest validity a server accepts for one token.
pub const MAX_TOKEN_TTL_MS: i64 = 5 * 60 * 1000;
/// Clock skew tolerated between client and server.
pub const MAX_CLOCK_SKEW_MS: i64 = 60 * 1000;
/// gRPC metadata key carrying the token.
pub const AUTH_METADATA_KEY: &str = "authorization";
const TOKEN_DOMAIN: &[u8] = b"wdbx-token-v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenClaims {
    pub v: u8,
    pub key_id: String,
    pub issued_ms: i64,
    pub expiry_ms: i64,
    pub nonce: [u8; 16],
    pub audience: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignedToken {
    claims: TokenClaims,
    sig: Vec<u8>,
}

fn claims_digest(claims: &TokenClaims) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(TOKEN_DOMAIN);
    h.update(to_canonical_bytes(claims)?);
    Ok(h.finalize().into())
}

/// A client's signing identity, stored as an owner-only file.
pub struct ClientKey {
    signer: NodeSigner,
}

#[derive(Serialize, Deserialize)]
struct ClientKeyFile {
    v: u8,
    secret: [u8; 32],
}

impl ClientKey {
    pub fn generate() -> Self {
        Self {
            signer: NodeSigner::generate(),
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        ensure_private(path)?;
        let f: ClientKeyFile = from_canonical_bytes(&std::fs::read(path)?)?;
        Ok(Self {
            signer: NodeSigner::from_secret(f.secret),
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let f = ClientKeyFile {
            v: 1,
            secret: self.signer.secret_bytes(),
        };
        write_atomic_private(path, &to_canonical_bytes(&f)?)
    }

    pub fn key_id(&self) -> &str {
        &self.signer.key_id
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signer.verifying_key_bytes()
    }

    /// Mints a fresh token valid for `ttl_ms` from `now_ms`.
    pub fn mint(&self, now_ms: i64, ttl_ms: i64) -> Result<String> {
        let mut nonce = [0u8; 16];
        rand::fill(&mut nonce);
        let claims = TokenClaims {
            v: 1,
            key_id: self.signer.key_id.clone(),
            issued_ms: now_ms,
            expiry_ms: now_ms + ttl_ms,
            nonce,
            audience: TOKEN_AUDIENCE.into(),
        };
        let sig = self.signer.sign_digest(&claims_digest(&claims)?).to_vec();
        Ok(hex::encode(to_canonical_bytes(&SignedToken {
            claims,
            sig,
        })?))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthorizedKey {
    pub key_id: String,
    pub public_key: [u8; 32],
    pub label: String,
}

/// The server's allowlist, `authorized_keys.cbor` (owner-only).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthorizedKeys {
    pub keys: BTreeMap<String, AuthorizedKey>,
}

impl AuthorizedKeys {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        ensure_private(path)?;
        from_canonical_bytes(&std::fs::read(path)?)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic_private(path, &to_canonical_bytes(self)?)
    }

    pub fn authorize(&mut self, public_key: [u8; 32], label: impl Into<String>) -> String {
        let key_id = compute_key_id(&public_key);
        self.keys.insert(
            key_id.clone(),
            AuthorizedKey {
                key_id: key_id.clone(),
                public_key,
                label: label.into(),
            },
        );
        key_id
    }

    pub fn revoke(&mut self, key_id: &str) -> bool {
        self.keys.remove(key_id).is_some()
    }
}

/// Why a token was refused. The server maps every variant to `UNAUTHENTICATED`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    Missing,
    Malformed,
    UnknownKey,
    BadSignature,
    Expired,
    NotYetValid,
    TtlTooLong,
    WrongAudience,
    Replayed,
    /// The replay cache is full; retry shortly.
    Overloaded,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            AuthError::Missing => "missing token",
            AuthError::Malformed => "malformed token",
            AuthError::UnknownKey => "key not authorized",
            AuthError::BadSignature => "bad signature",
            AuthError::Expired => "token expired",
            AuthError::NotYetValid => "token not yet valid",
            AuthError::TtlTooLong => "token lifetime exceeds limit",
            AuthError::WrongAudience => "wrong audience",
            AuthError::Replayed => "token replayed",
            AuthError::Overloaded => "too many outstanding tokens; retry shortly",
        };
        f.write_str(s)
    }
}

/// Most nonces remembered at once. Beyond this, new tokens are refused (fail closed) until old
/// ones age out; at the client's 30 s TTL this admits well over 1k requests per second.
pub const MAX_REMEMBERED_NONCES: usize = 200_000;

struct KeyState {
    keys: Arc<AuthorizedKeys>,
    mtime: Option<SystemTime>,
}

#[derive(Default)]
struct ReplayCache {
    /// Ordered by `(forget_after_ms, nonce)` so pruning only touches expired entries.
    by_expiry: BTreeSet<(i64, [u8; 16])>,
    seen: HashSet<[u8; 16]>,
}

/// Verifies tokens against `authorized_keys.cbor`, reloading the file when it changes so
/// authorize/revoke take effect without a restart.
pub struct TokenVerifier {
    path: PathBuf,
    keys: Mutex<KeyState>,
    replay: Mutex<ReplayCache>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A panic elsewhere must not turn into a permanent authentication outage.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl TokenVerifier {
    pub fn open(path: &Path) -> Result<Self> {
        let keys = AuthorizedKeys::load(path)?;
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        Ok(Self {
            path: path.to_path_buf(),
            keys: Mutex::new(KeyState {
                keys: Arc::new(keys),
                mtime,
            }),
            replay: Mutex::new(ReplayCache::default()),
        })
    }

    pub fn authorized_count(&self) -> usize {
        self.current_keys().keys.len()
    }

    fn current_keys(&self) -> Arc<AuthorizedKeys> {
        let mut st = lock(&self.keys);
        let mtime = std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok();
        if mtime != st.mtime {
            // A missing, unreadable or loosely permissioned file authorizes nobody (fail closed).
            st.keys = Arc::new(AuthorizedKeys::load(&self.path).unwrap_or_default());
            st.mtime = mtime;
        }
        st.keys.clone()
    }

    /// Whether `key_id` is in the allowlist right now (the file is re-read when it changes).
    /// Long-lived streams use this to stop serving a key that was revoked after they opened.
    pub fn is_authorized(&self, key_id: &str) -> bool {
        self.current_keys().keys.contains_key(key_id)
    }

    /// Returns the authenticated key id.
    pub fn verify(
        &self,
        token: Option<&str>,
        now_ms: i64,
    ) -> std::result::Result<String, AuthError> {
        let token = token.ok_or(AuthError::Missing)?;
        let token = token.strip_prefix("Bearer ").unwrap_or(token);
        let bytes = hex::decode(token).map_err(|_| AuthError::Malformed)?;
        let signed: SignedToken = from_canonical_bytes(&bytes).map_err(|_| AuthError::Malformed)?;
        let c = &signed.claims;
        if c.v != 1 {
            return Err(AuthError::Malformed);
        }
        if c.audience != TOKEN_AUDIENCE {
            return Err(AuthError::WrongAudience);
        }
        let sig: [u8; 64] = signed
            .sig
            .as_slice()
            .try_into()
            .map_err(|_| AuthError::Malformed)?;

        // Signature check runs without holding any lock.
        let keys = self.current_keys();
        let key = keys.keys.get(&c.key_id).ok_or(AuthError::UnknownKey)?;
        if compute_key_id(&key.public_key) != key.key_id {
            return Err(AuthError::UnknownKey);
        }
        let digest = claims_digest(c).map_err(|_| AuthError::Malformed)?;
        verify_digest_signature(&key.public_key, &digest, &sig)
            .map_err(|_| AuthError::BadSignature)?;

        // Claims are attacker-chosen: checked arithmetic only.
        let ttl = c
            .expiry_ms
            .checked_sub(c.issued_ms)
            .ok_or(AuthError::TtlTooLong)?;
        if !(0..=MAX_TOKEN_TTL_MS).contains(&ttl) {
            return Err(AuthError::TtlTooLong);
        }
        if c.issued_ms > now_ms.saturating_add(MAX_CLOCK_SKEW_MS) {
            return Err(AuthError::NotYetValid);
        }
        let forget_after = c.expiry_ms.saturating_add(MAX_CLOCK_SKEW_MS);
        if forget_after < now_ms {
            return Err(AuthError::Expired);
        }

        let mut r = lock(&self.replay);
        while let Some(&(t, n)) = r.by_expiry.first() {
            if t >= now_ms {
                break;
            }
            r.by_expiry.pop_first();
            r.seen.remove(&n);
        }
        if r.seen.contains(&c.nonce) {
            return Err(AuthError::Replayed);
        }
        if r.seen.len() >= MAX_REMEMBERED_NONCES {
            return Err(AuthError::Overloaded);
        }
        r.seen.insert(c.nonce);
        r.by_expiry.insert((forget_after, c.nonce));
        Ok(c.key_id.clone())
    }
}

impl From<AuthError> for WdbxError {
    fn from(e: AuthError) -> Self {
        WdbxError::KeyError(format!("authentication failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, ClientKey, TokenVerifier) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys.cbor");
        let key = ClientKey::generate();
        let mut ak = AuthorizedKeys::default();
        ak.authorize(key.public_key(), "test");
        ak.save(&path).unwrap();
        let v = TokenVerifier::open(&path).unwrap();
        (dir, key, v)
    }

    #[test]
    fn valid_token_accepted_once_and_replay_refused() {
        let (_d, key, v) = setup();
        let t = key.mint(1_000_000, 30_000).unwrap();
        assert_eq!(v.verify(Some(&t), 1_000_100).unwrap(), key.key_id());
        assert_eq!(v.verify(Some(&t), 1_000_200), Err(AuthError::Replayed));
        let bearer = format!("Bearer {}", key.mint(1_000_000, 30_000).unwrap());
        assert!(v.verify(Some(&bearer), 1_000_100).is_ok());
    }

    #[test]
    fn missing_expired_future_long_and_forged_tokens_refused() {
        let (_d, key, v) = setup();
        assert_eq!(v.verify(None, 0), Err(AuthError::Missing));
        assert_eq!(v.verify(Some("zz"), 0), Err(AuthError::Malformed));
        let old = key.mint(1_000, 10_000).unwrap();
        assert_eq!(v.verify(Some(&old), 10_000_000), Err(AuthError::Expired));
        let future = key.mint(10_000_000, 10_000).unwrap();
        assert_eq!(v.verify(Some(&future), 1_000), Err(AuthError::NotYetValid));
        let long = key.mint(1_000, MAX_TOKEN_TTL_MS + 1).unwrap();
        assert_eq!(v.verify(Some(&long), 1_000), Err(AuthError::TtlTooLong));
        let stranger = ClientKey::generate().mint(1_000, 10_000).unwrap();
        assert_eq!(v.verify(Some(&stranger), 1_000), Err(AuthError::UnknownKey));

        // Flip one claim byte after signing: the signature no longer covers it.
        let mut signed: SignedToken =
            from_canonical_bytes(&hex::decode(key.mint(1_000, 10_000).unwrap()).unwrap()).unwrap();
        signed.claims.expiry_ms += 1;
        let forged = hex::encode(to_canonical_bytes(&signed).unwrap());
        assert_eq!(v.verify(Some(&forged), 1_000), Err(AuthError::BadSignature));
    }

    #[test]
    fn extreme_claims_are_rejected_without_panicking() {
        let (_d, key, v) = setup();
        // Sign arbitrary claims directly with the authorized key.
        let mint = |issued: i64, expiry: i64| {
            let claims = TokenClaims {
                v: 1,
                key_id: key.key_id().to_owned(),
                issued_ms: issued,
                expiry_ms: expiry,
                nonce: [3u8; 16],
                audience: TOKEN_AUDIENCE.into(),
            };
            let sig = key
                .signer
                .sign_digest(&claims_digest(&claims).unwrap())
                .to_vec();
            hex::encode(to_canonical_bytes(&SignedToken { claims, sig }).unwrap())
        };
        assert_eq!(
            v.verify(Some(&mint(i64::MIN, i64::MAX)), 0),
            Err(AuthError::TtlTooLong)
        );
        assert_eq!(
            v.verify(Some(&mint(i64::MAX, i64::MIN)), 0),
            Err(AuthError::TtlTooLong)
        );
        assert_eq!(
            v.verify(Some(&mint(i64::MAX - 10, i64::MAX)), i64::MIN),
            Err(AuthError::NotYetValid)
        );
        assert_eq!(
            v.verify(Some(&mint(i64::MIN, i64::MIN + 10)), i64::MAX),
            Err(AuthError::Expired)
        );
        // The verifier still works afterwards.
        assert!(
            v.verify(Some(&key.mint(1_000, 10_000).unwrap()), 1_000)
                .is_ok()
        );
    }

    #[test]
    fn replay_cache_forgets_only_expired_nonces() {
        let (_d, key, v) = setup();
        let t = key.mint(1_000, 10_000).unwrap();
        assert!(v.verify(Some(&t), 1_000).is_ok());
        // Still inside expiry + skew: remembered.
        assert_eq!(v.verify(Some(&t), 70_000), Err(AuthError::Replayed));
        // Past expiry + skew the token is refused as expired, never accepted again.
        assert_eq!(v.verify(Some(&t), 80_000), Err(AuthError::Expired));
        // Pruning runs on the next verify that reaches the cache.
        assert!(
            v.verify(Some(&key.mint(80_000, 10_000).unwrap()), 80_000)
                .is_ok()
        );
        assert_eq!(lock(&v.replay).seen.len(), 1, "expired nonce pruned");
    }

    #[test]
    fn revocation_takes_effect_without_restart() {
        let (d, key, v) = setup();
        assert!(
            v.verify(Some(&key.mint(1_000, 10_000).unwrap()), 1_000)
                .is_ok()
        );
        let path = d.path().join("authorized_keys.cbor");
        let mut ak = AuthorizedKeys::load(&path).unwrap();
        assert!(ak.revoke(key.key_id()));
        // Ensure a visible mtime change even on coarse-timestamp filesystems.
        std::thread::sleep(std::time::Duration::from_millis(20));
        ak.save(&path).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(1))
            .unwrap();
        assert_eq!(
            v.verify(Some(&key.mint(1_000, 10_000).unwrap()), 1_000),
            Err(AuthError::UnknownKey)
        );
    }

    #[test]
    fn client_key_roundtrips_and_loose_permissions_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("client.key");
        let k = ClientKey::generate();
        k.save(&p).unwrap();
        assert_eq!(ClientKey::load(&p).unwrap().key_id(), k.key_id());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(ClientKey::load(&p).is_err());
        }
    }
}
