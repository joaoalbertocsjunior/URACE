//! `urace-authority::token` — canonical, replay-protected authorization token.
//!
//! Glue layer bridging PDP decisions to any transport (in-process, gRPC, DHT,
//! settlement path) that needs to carry an `AuthorizationDecision` with
//! cryptographic provenance. Per project gap-glue plan item **#1**.
//!
//! ## Shape
//! `AuthorityToken` canonically encodes:
//!   * domain tag (`urace.authority.token.v1`)
//!   * schema version (`TOKEN_VERSION`)
//!   * `subject` principal id
//!   * `capability_id` (the capability the token authorizes — explicit binding;
//!     the same decision over a different capability does not verify)
//!   * `AuthorizationDecision`
//!   * 32-byte nonce (replay-unique within the registry window)
//!   * `issued_at_epoch` / `expires_at_epoch`
//!   * signer Ed25519 verifying key
//!
//! The signed payload is a length-prefixed byte string (no serde ambiguity —
//! see [`AuthorityToken::canonical_bytes`]). Signature is Ed25519 via
//! `ed25519-dalek`, matching the fleet-policy / DSSE signing surface already
//! in this crate.
//!
//! ## Invariants (fail-closed — any violation ⇒ `verify` returns `Err`)
//!   * **BadVersion** — version ≠ `TOKEN_VERSION`.
//!   * **NotYetValid** — `issued_at_epoch > now + clock_skew_tolerance_epochs`.
//!   * **Expired** — `expires_at_epoch <= now`.
//!   * **BadExpiryWindow** — `issued_at_epoch >= expires_at_epoch`.
//!   * **UnknownSigner** — signer key not in the trusted-signer set.
//!   * **SignatureInvalid** — Ed25519 verify fails over canonical bytes.
//!   * **Replay** — `(signer_pub, nonce)` already present in `NonceRegistry`
//!     and not yet evicted.
//!
//! A verified token still carries its decision: callers must re-check
//! `AuthorizationDecision::is_allow_fresh(now_epoch)` before granting access.
//! Verify only certifies *provenance + freshness + uniqueness*, not permission.

use crate::pdp::{AuthorizationDecision, PrincipalId};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Domain separator pinned into every canonical byte string. Hard-coded.
pub const TOKEN_DOMAIN: &[u8] = b"urace.authority.token.v1";

/// Wire schema version. Monotonic; a bump is a protocol break.
pub const TOKEN_VERSION: u32 = 1;

/// Hard upper bound on `expires_at_epoch - issued_at_epoch`.
/// Prevents effectively-permanent tokens.
pub const MAX_LIFETIME_EPOCHS: u64 = 86_400; // ≈ 1 day at 1 s/epoch.

/// Default bounded-registry capacity. Exceeding this evicts the entry with the
/// earliest `expires_at_epoch`. Replay check still runs — eviction never
/// admits a duplicate inside the eviction window.
pub const DEFAULT_NONCE_REGISTRY_CAPACITY: usize = 10_000;

/// Signed authority token.
///
/// `signature` covers [`AuthorityToken::canonical_bytes`] over every field
/// except `signature` itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityToken {
    pub version: u32,
    pub subject: PrincipalId,
    pub capability_id: String,
    pub decision: AuthorizationDecision,
    #[serde(with = "serde_bytes")]
    pub nonce: Vec<u8>,
    pub issued_at_epoch: u64,
    pub expires_at_epoch: u64,
    #[serde(with = "serde_bytes")]
    pub signer_pub: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub signature: Vec<u8>,
}

/// Errors surfaced by [`AuthorityToken::verify`] /
/// [`NonceRegistry::check_and_insert`]. All variants are fail-closed outcomes.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("token version {actual} unsupported (expected {expected})")]
    BadVersion { expected: u32, actual: u32 },
    #[error("issued_at_epoch {issued} is in the future (now {now}, skew tolerance {skew})")]
    NotYetValid { issued: u64, now: u64, skew: u64 },
    #[error("token expired at epoch {expires} (now {now})")]
    Expired { expires: u64, now: u64 },
    #[error("expiry window invalid: issued_at {issued} >= expires_at {expires}")]
    BadExpiryWindow { issued: u64, expires: u64 },
    #[error("token lifetime {lifetime} exceeds max {max}")]
    LifetimeTooLong { lifetime: u64, max: u64 },
    #[error("signer key not in trusted set")]
    UnknownSigner,
    #[error("signature failed Ed25519 verification")]
    SignatureInvalid,
    #[error("nonce already consumed")]
    Replay,
    #[error("nonce length {actual} invalid (expected 32)")]
    BadNonceLength { actual: usize },
    #[error("signer_pub length {actual} invalid (expected 32)")]
    BadSignerPubLength { actual: usize },
    #[error("signature length {actual} invalid (expected 64)")]
    BadSignatureLength { actual: usize },
    #[error("capability_id empty")]
    EmptyCapabilityId,
    #[error("subject empty")]
    EmptySubject,
}

impl AuthorityToken {
    /// Produce a signed token over the canonical bytes.
    ///
    /// `nonce` must be 32 fresh random bytes. Callers are responsible for
    /// deriving `nonce` from a CSPRNG at the point of token mint.
    #[allow(clippy::too_many_arguments)]
    pub fn sign(
        signing_key: &SigningKey,
        subject: PrincipalId,
        capability_id: impl Into<String>,
        decision: AuthorizationDecision,
        nonce: [u8; 32],
        issued_at_epoch: u64,
        expires_at_epoch: u64,
    ) -> Result<Self, TokenError> {
        let capability_id = capability_id.into();
        if capability_id.is_empty() {
            return Err(TokenError::EmptyCapabilityId);
        }
        if subject.0.is_empty() {
            return Err(TokenError::EmptySubject);
        }
        if issued_at_epoch >= expires_at_epoch {
            return Err(TokenError::BadExpiryWindow {
                issued: issued_at_epoch,
                expires: expires_at_epoch,
            });
        }
        let lifetime = expires_at_epoch - issued_at_epoch;
        if lifetime > MAX_LIFETIME_EPOCHS {
            return Err(TokenError::LifetimeTooLong {
                lifetime,
                max: MAX_LIFETIME_EPOCHS,
            });
        }
        let signer_pub = signing_key.verifying_key().to_bytes().to_vec();
        let msg = canonical_bytes_for(
            TOKEN_VERSION,
            &subject,
            &capability_id,
            &decision,
            &nonce,
            issued_at_epoch,
            expires_at_epoch,
            &signer_pub,
        );
        let signature: Signature = signing_key.sign(&msg);
        Ok(Self {
            version: TOKEN_VERSION,
            subject,
            capability_id,
            decision,
            nonce: nonce.to_vec(),
            issued_at_epoch,
            expires_at_epoch,
            signer_pub,
            signature: signature.to_bytes().to_vec(),
        })
    }

    /// Return the byte string the signer signed over. Deterministic and
    /// byte-identical for identical inputs; two distinct token contents produce
    /// distinct canonical bytes.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        canonical_bytes_for(
            self.version,
            &self.subject,
            &self.capability_id,
            &self.decision,
            &self.nonce,
            self.issued_at_epoch,
            self.expires_at_epoch,
            &self.signer_pub,
        )
    }

    /// Verify token signature + freshness + uniqueness.
    ///
    /// * `now_epoch` — current epoch counter.
    /// * `clock_skew_tolerance_epochs` — accepted drift for `issued_at_epoch`.
    /// * `trusted_signers` — allow-list of 32-byte Ed25519 public keys.
    /// * `registry` — bounded nonce store consulted for replay rejection.
    ///
    /// Returns `Ok(())` only when every invariant holds. The underlying
    /// decision is **not** returned — callers inspect `token.decision` after
    /// verify and gate on `decision.is_allow_fresh(now_epoch)`.
    pub fn verify(
        &self,
        now_epoch: u64,
        clock_skew_tolerance_epochs: u64,
        trusted_signers: &BTreeSet<[u8; 32]>,
        registry: &mut NonceRegistry,
    ) -> Result<(), TokenError> {
        if self.version != TOKEN_VERSION {
            return Err(TokenError::BadVersion {
                expected: TOKEN_VERSION,
                actual: self.version,
            });
        }
        if self.capability_id.is_empty() {
            return Err(TokenError::EmptyCapabilityId);
        }
        if self.subject.0.is_empty() {
            return Err(TokenError::EmptySubject);
        }
        if self.nonce.len() != 32 {
            return Err(TokenError::BadNonceLength {
                actual: self.nonce.len(),
            });
        }
        if self.signer_pub.len() != 32 {
            return Err(TokenError::BadSignerPubLength {
                actual: self.signer_pub.len(),
            });
        }
        if self.signature.len() != 64 {
            return Err(TokenError::BadSignatureLength {
                actual: self.signature.len(),
            });
        }
        if self.issued_at_epoch >= self.expires_at_epoch {
            return Err(TokenError::BadExpiryWindow {
                issued: self.issued_at_epoch,
                expires: self.expires_at_epoch,
            });
        }
        let lifetime = self.expires_at_epoch - self.issued_at_epoch;
        if lifetime > MAX_LIFETIME_EPOCHS {
            return Err(TokenError::LifetimeTooLong {
                lifetime,
                max: MAX_LIFETIME_EPOCHS,
            });
        }
        if self.issued_at_epoch > now_epoch.saturating_add(clock_skew_tolerance_epochs) {
            return Err(TokenError::NotYetValid {
                issued: self.issued_at_epoch,
                now: now_epoch,
                skew: clock_skew_tolerance_epochs,
            });
        }
        if self.expires_at_epoch <= now_epoch {
            return Err(TokenError::Expired {
                expires: self.expires_at_epoch,
                now: now_epoch,
            });
        }

        let mut signer_arr = [0u8; 32];
        signer_arr.copy_from_slice(&self.signer_pub);
        if !trusted_signers.contains(&signer_arr) {
            return Err(TokenError::UnknownSigner);
        }

        let vk = VerifyingKey::from_bytes(&signer_arr).map_err(|_| TokenError::UnknownSigner)?;
        let mut sig_arr = [0u8; 64];
        sig_arr.copy_from_slice(&self.signature);
        let sig = Signature::from_bytes(&sig_arr);
        vk.verify(&self.canonical_bytes(), &sig)
            .map_err(|_| TokenError::SignatureInvalid)?;

        let mut nonce_arr = [0u8; 32];
        nonce_arr.copy_from_slice(&self.nonce);
        registry.check_and_insert(signer_arr, nonce_arr, self.expires_at_epoch, now_epoch)
    }
}

/// Build canonical signed-payload bytes from component fields. Length-prefix
/// every variable-size field with a little-endian `u64` length so that
/// concatenation remains unambiguous across all inputs. Fixed-size and
/// enum-tag fields are appended directly.
#[allow(clippy::too_many_arguments)]
fn canonical_bytes_for(
    version: u32,
    subject: &PrincipalId,
    capability_id: &str,
    decision: &AuthorizationDecision,
    nonce: &[u8],
    issued_at_epoch: u64,
    expires_at_epoch: u64,
    signer_pub: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    write_bytes(&mut out, TOKEN_DOMAIN);
    out.extend_from_slice(&version.to_le_bytes());
    write_bytes(&mut out, subject.0.as_bytes());
    write_bytes(&mut out, capability_id.as_bytes());
    write_decision(&mut out, decision);
    write_bytes(&mut out, nonce);
    out.extend_from_slice(&issued_at_epoch.to_le_bytes());
    out.extend_from_slice(&expires_at_epoch.to_le_bytes());
    write_bytes(&mut out, signer_pub);
    out
}

fn write_bytes(buf: &mut Vec<u8>, b: &[u8]) {
    buf.extend_from_slice(&(b.len() as u64).to_le_bytes());
    buf.extend_from_slice(b);
}

fn write_decision(buf: &mut Vec<u8>, d: &AuthorizationDecision) {
    match d {
        AuthorizationDecision::Allow => {
            buf.push(0u8);
        }
        AuthorizationDecision::AllowBounded {
            issued_at_epoch,
            expires_at_epoch,
        } => {
            buf.push(1u8);
            buf.extend_from_slice(&issued_at_epoch.to_le_bytes());
            buf.extend_from_slice(&expires_at_epoch.to_le_bytes());
        }
        AuthorizationDecision::Deny(reason) => {
            buf.push(2u8);
            write_bytes(buf, reason.as_bytes());
        }
        AuthorizationDecision::Escalate(reason) => {
            buf.push(3u8);
            write_bytes(buf, reason.as_bytes());
        }
    }
}

/// Bounded `(signer_pub, nonce)` replay registry.
///
/// Membership indexed by `(signer_pub, nonce)`; secondary ordering by
/// `(expires_at_epoch, signer_pub, nonce)` to enable deterministic eviction of
/// the entry closest to expiry when capacity is reached. Expired entries are
/// garbage-collected lazily on every `check_and_insert` call.
#[derive(Debug, Clone)]
pub struct NonceRegistry {
    capacity: usize,
    members: BTreeMap<([u8; 32], [u8; 32]), u64>,
    by_expiry: BTreeSet<(u64, [u8; 32], [u8; 32])>,
}

impl NonceRegistry {
    /// New registry with explicit capacity. Panics are impossible — callers
    /// may pass any `usize`; capacity `0` means every insert evicts itself
    /// immediately (effectively no replay protection; use with care).
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            members: BTreeMap::new(),
            by_expiry: BTreeSet::new(),
        }
    }

    /// Current number of live entries (post-GC is handled during inserts).
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// `true` when zero entries are present.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Insert `(signer, nonce)` iff absent. Returns `Err(Replay)` when the
    /// pair is already present and not yet expired.
    ///
    /// Side effects:
    ///   * expired entries (`expires_at_epoch <= now_epoch`) are purged first;
    ///   * if capacity is reached after GC, the entry with the earliest
    ///     `(expires_at_epoch, signer, nonce)` is evicted deterministically.
    pub fn check_and_insert(
        &mut self,
        signer_pub: [u8; 32],
        nonce: [u8; 32],
        expires_at_epoch: u64,
        now_epoch: u64,
    ) -> Result<(), TokenError> {
        self.gc(now_epoch);
        if self.members.contains_key(&(signer_pub, nonce)) {
            return Err(TokenError::Replay);
        }
        if self.capacity == 0 {
            // No-op: every insert is immediately "evicted" — we still reject
            // the duplicate above, but membership never grows.
            return Ok(());
        }
        if self.members.len() >= self.capacity {
            if let Some(&(e, s, n)) = self.by_expiry.iter().next() {
                self.by_expiry.remove(&(e, s, n));
                self.members.remove(&(s, n));
            }
        }
        self.members.insert((signer_pub, nonce), expires_at_epoch);
        self.by_expiry
            .insert((expires_at_epoch, signer_pub, nonce));
        Ok(())
    }

    fn gc(&mut self, now_epoch: u64) {
        while let Some(&(e, s, n)) = self.by_expiry.iter().next() {
            if e > now_epoch {
                break;
            }
            self.by_expiry.remove(&(e, s, n));
            self.members.remove(&(s, n));
        }
    }
}

impl Default for NonceRegistry {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_NONCE_REGISTRY_CAPACITY)
    }
}

// ─────────────────────────────── tests ───────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;
    use rand::RngCore;

    fn fresh_key() -> SigningKey {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        SigningKey::from_bytes(&bytes)
    }

    fn fresh_nonce() -> [u8; 32] {
        let mut n = [0u8; 32];
        OsRng.fill_bytes(&mut n);
        n
    }

    fn trusted_set(k: &SigningKey) -> BTreeSet<[u8; 32]> {
        let mut s = BTreeSet::new();
        s.insert(k.verifying_key().to_bytes());
        s
    }

    #[test]
    fn sign_verify_allow_roundtrip() {
        let k = fresh_key();
        let n = fresh_nonce();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer-1".into()),
            "exchange.borrow",
            AuthorizationDecision::Allow,
            n,
            100,
            200,
        )
        .expect("sign");
        let trusted = trusted_set(&k);
        let mut reg = NonceRegistry::with_capacity(16);
        tok.verify(150, 2, &trusted, &mut reg).expect("verify");
    }

    #[test]
    fn sign_verify_allow_bounded_roundtrip() {
        let k = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer-2".into()),
            "exchange.mint",
            AuthorizationDecision::AllowBounded {
                issued_at_epoch: 10,
                expires_at_epoch: 50,
            },
            fresh_nonce(),
            10,
            60,
        )
        .expect("sign");
        let mut reg = NonceRegistry::with_capacity(16);
        tok.verify(30, 2, &trusted_set(&k), &mut reg).expect("ok");
    }

    #[test]
    fn sign_verify_deny_roundtrip() {
        let k = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer-3".into()),
            "governance.emergency.HaltProtocol",
            AuthorizationDecision::Deny("reserved phrase".into()),
            fresh_nonce(),
            1,
            100,
        )
        .expect("sign");
        let mut reg = NonceRegistry::with_capacity(16);
        tok.verify(2, 0, &trusted_set(&k), &mut reg).expect("ok");
        // Decision transits intact — verify provenance, not permission.
        assert!(matches!(
            tok.decision,
            AuthorizationDecision::Deny(ref r) if r == "reserved phrase"
        ));
        assert!(!tok.decision.is_allow());
    }

    #[test]
    fn sign_verify_escalate_roundtrip() {
        let k = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer-4".into()),
            "governance.signer_set.AddSigner",
            AuthorizationDecision::Escalate("human review".into()),
            fresh_nonce(),
            1,
            100,
        )
        .expect("sign");
        let mut reg = NonceRegistry::with_capacity(16);
        tok.verify(2, 0, &trusted_set(&k), &mut reg).expect("ok");
    }

    #[test]
    fn canonical_bytes_are_deterministic() {
        let k = fresh_key();
        let n = fresh_nonce();
        let a = AuthorityToken::sign(
            &k,
            PrincipalId("peer-x".into()),
            "cap-a",
            AuthorizationDecision::Allow,
            n,
            1,
            10,
        )
        .unwrap();
        let b = AuthorityToken::sign(
            &k,
            PrincipalId("peer-x".into()),
            "cap-a",
            AuthorizationDecision::Allow,
            n,
            1,
            10,
        )
        .unwrap();
        assert_eq!(a.canonical_bytes(), b.canonical_bytes());
        // Ed25519 signatures are deterministic over identical inputs.
        assert_eq!(a.signature, b.signature);
    }

    #[test]
    fn capability_binding_distinguishes_tokens() {
        let k = fresh_key();
        let n = fresh_nonce();
        let a = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap-a",
            AuthorizationDecision::Allow,
            n,
            1,
            10,
        )
        .unwrap();
        let b = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap-b",
            AuthorizationDecision::Allow,
            n,
            1,
            10,
        )
        .unwrap();
        assert_ne!(a.canonical_bytes(), b.canonical_bytes());
        assert_ne!(a.signature, b.signature);
    }

    #[test]
    fn tamper_subject_fails_verify() {
        let k = fresh_key();
        let mut tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        tok.subject = PrincipalId("evil".into());
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::SignatureInvalid)
        );
    }

    #[test]
    fn tamper_decision_fails_verify() {
        let k = fresh_key();
        let mut tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        tok.decision = AuthorizationDecision::Deny("x".into());
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::SignatureInvalid)
        );
    }

    #[test]
    fn expired_token_fails_verify() {
        let k = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(10, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::Expired {
                expires: 10,
                now: 10
            })
        );
    }

    #[test]
    fn not_yet_valid_rejects_outside_skew() {
        let k = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            100,
            200,
        )
        .unwrap();
        let mut reg = NonceRegistry::with_capacity(4);
        assert!(matches!(
            tok.verify(10, 5, &trusted_set(&k), &mut reg),
            Err(TokenError::NotYetValid { .. })
        ));
    }

    #[test]
    fn replay_rejected() {
        let k = fresh_key();
        let n = fresh_nonce();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            n,
            1,
            100,
        )
        .unwrap();
        let mut reg = NonceRegistry::with_capacity(4);
        tok.verify(2, 0, &trusted_set(&k), &mut reg).unwrap();
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::Replay)
        );
    }

    #[test]
    fn unknown_signer_rejected() {
        let k = fresh_key();
        let other = fresh_key();
        let tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&other), &mut reg),
            Err(TokenError::UnknownSigner)
        );
    }

    #[test]
    fn bad_version_rejected() {
        let k = fresh_key();
        let mut tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        tok.version = TOKEN_VERSION + 1;
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::BadVersion {
                expected: TOKEN_VERSION,
                actual: TOKEN_VERSION + 1,
            })
        );
    }

    #[test]
    fn lifetime_cap_enforced_at_sign() {
        let k = fresh_key();
        let err = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            0,
            MAX_LIFETIME_EPOCHS + 2,
        )
        .unwrap_err();
        assert!(matches!(err, TokenError::LifetimeTooLong { .. }));
    }

    #[test]
    fn empty_capability_rejected_at_sign() {
        let k = fresh_key();
        assert_eq!(
            AuthorityToken::sign(
                &k,
                PrincipalId("peer".into()),
                "",
                AuthorizationDecision::Allow,
                fresh_nonce(),
                1,
                10,
            )
            .unwrap_err(),
            TokenError::EmptyCapabilityId
        );
    }

    #[test]
    fn empty_subject_rejected_at_sign() {
        let k = fresh_key();
        assert_eq!(
            AuthorityToken::sign(
                &k,
                PrincipalId("".into()),
                "cap",
                AuthorizationDecision::Allow,
                fresh_nonce(),
                1,
                10,
            )
            .unwrap_err(),
            TokenError::EmptySubject
        );
    }

    #[test]
    fn bad_expiry_window_rejected_at_sign() {
        let k = fresh_key();
        assert_eq!(
            AuthorityToken::sign(
                &k,
                PrincipalId("peer".into()),
                "cap",
                AuthorizationDecision::Allow,
                fresh_nonce(),
                10,
                10,
            )
            .unwrap_err(),
            TokenError::BadExpiryWindow {
                issued: 10,
                expires: 10,
            }
        );
    }

    #[test]
    fn registry_evicts_earliest_at_capacity() {
        let mut reg = NonceRegistry::with_capacity(2);
        let signer = [0u8; 32];
        reg.check_and_insert(signer, [1u8; 32], 100, 1).unwrap();
        reg.check_and_insert(signer, [2u8; 32], 200, 1).unwrap();
        // Third insert forces eviction of expires=100 entry.
        reg.check_and_insert(signer, [3u8; 32], 300, 1).unwrap();
        assert_eq!(reg.len(), 2);
        // The evicted nonce is now insertable again.
        reg.check_and_insert(signer, [1u8; 32], 400, 1).unwrap();
        assert_eq!(reg.len(), 2);
    }

    #[test]
    fn registry_gc_drops_expired_on_insert() {
        let mut reg = NonceRegistry::with_capacity(16);
        let signer = [0u8; 32];
        reg.check_and_insert(signer, [1u8; 32], 10, 1).unwrap();
        reg.check_and_insert(signer, [2u8; 32], 20, 1).unwrap();
        // Now = 15 → nonce 1 (expires=10) is GC'd.
        reg.check_and_insert(signer, [3u8; 32], 100, 15).unwrap();
        assert_eq!(reg.len(), 2);
        // Re-insert of nonce 1 permitted because it was evicted.
        reg.check_and_insert(signer, [1u8; 32], 200, 15).unwrap();
    }

    #[test]
    fn registry_same_nonce_different_signers_both_accepted() {
        let mut reg = NonceRegistry::with_capacity(8);
        let s1 = [1u8; 32];
        let s2 = [2u8; 32];
        reg.check_and_insert(s1, [9u8; 32], 100, 1).unwrap();
        reg.check_and_insert(s2, [9u8; 32], 100, 1).unwrap();
        assert_eq!(reg.len(), 2);
    }

    #[test]
    fn bad_nonce_length_rejected() {
        let k = fresh_key();
        let mut tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        tok.nonce = vec![0u8; 8];
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::BadNonceLength { actual: 8 })
        );
    }

    #[test]
    fn bad_signature_length_rejected() {
        let k = fresh_key();
        let mut tok = AuthorityToken::sign(
            &k,
            PrincipalId("peer".into()),
            "cap",
            AuthorizationDecision::Allow,
            fresh_nonce(),
            1,
            10,
        )
        .unwrap();
        tok.signature = vec![0u8; 10];
        let mut reg = NonceRegistry::with_capacity(4);
        assert_eq!(
            tok.verify(2, 0, &trusted_set(&k), &mut reg),
            Err(TokenError::BadSignatureLength { actual: 10 })
        );
    }

    #[test]
    fn canonical_bytes_differ_across_decisions() {
        let k = fresh_key();
        let n = fresh_nonce();
        let allow = AuthorityToken::sign(
            &k,
            PrincipalId("p".into()),
            "c",
            AuthorizationDecision::Allow,
            n,
            1,
            10,
        )
        .unwrap();
        let deny = AuthorityToken::sign(
            &k,
            PrincipalId("p".into()),
            "c",
            AuthorizationDecision::Deny("x".into()),
            n,
            1,
            10,
        )
        .unwrap();
        assert_ne!(allow.canonical_bytes(), deny.canonical_bytes());
    }
}
