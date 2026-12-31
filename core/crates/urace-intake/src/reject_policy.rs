//! Phase 0d.23 — Reject-variant governance gate.
//!
//! The pipeline emits several `Rejected(RejectReason)` variants. Not
//! every reason is safe to surface to a freeform caller — some (e.g.
//! `BlockedVerb`, `CatalogMismatch`) leak internal policy state and
//! must route to governance review instead. The default allow-list is
//! empty: *no* variant is surfaceable until governance has explicitly
//! admitted it via an Ed25519 quorum update.
//!
//! Fail-closed: on an unknown signer / insufficient quorum / stale
//! version / replayed policy_hash, the update is rejected and the
//! policy stays unchanged. `classify` on an unallowed variant returns
//! [`RejectRouting::EscalateToGovernance`] so the executor halts
//! instead of silently coercing.

use crate::conformance::RejectReason;
use crate::verb_catalog::GovernanceSigner;
use ed25519_dalek::{Signature, Verifier};
use parking_lot::RwLock;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Reject variants that governance explicitly curates. Mirrors
/// [`RejectReason`] but exposes an orderable, serializable surface so a
/// policy update hash is deterministic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GovernedRejectVariant {
    CatalogMismatch,
    ScopeStraddle,
    CompositionExcess,
    TtlExpired,
    DuplicateNonce,
    QuorumDivergent,
    DryRunFailed,
    UnknownVerb,
    BlockedVerb,
}

impl GovernedRejectVariant {
    pub fn tag(self) -> u8 {
        match self {
            GovernedRejectVariant::CatalogMismatch => 0,
            GovernedRejectVariant::ScopeStraddle => 1,
            GovernedRejectVariant::CompositionExcess => 2,
            GovernedRejectVariant::TtlExpired => 3,
            GovernedRejectVariant::DuplicateNonce => 4,
            GovernedRejectVariant::QuorumDivergent => 5,
            GovernedRejectVariant::DryRunFailed => 6,
            GovernedRejectVariant::UnknownVerb => 7,
            GovernedRejectVariant::BlockedVerb => 8,
        }
    }

    pub fn from_reason(r: RejectReason) -> Self {
        match r {
            RejectReason::CatalogMismatch => GovernedRejectVariant::CatalogMismatch,
            RejectReason::ScopeStraddle => GovernedRejectVariant::ScopeStraddle,
            RejectReason::CompositionExcess => GovernedRejectVariant::CompositionExcess,
            RejectReason::TtlExpired => GovernedRejectVariant::TtlExpired,
            RejectReason::DuplicateNonce => GovernedRejectVariant::DuplicateNonce,
            RejectReason::QuorumDivergent => GovernedRejectVariant::QuorumDivergent,
            RejectReason::DryRunFailed => GovernedRejectVariant::DryRunFailed,
            RejectReason::UnknownVerb => GovernedRejectVariant::UnknownVerb,
            RejectReason::BlockedVerb => GovernedRejectVariant::BlockedVerb,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectRouting {
    /// Variant is allow-listed — pipeline may surface it to caller.
    Surface,
    /// Variant is not allow-listed — route to governance for review.
    EscalateToGovernance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectPolicy {
    pub version: u32,
    pub allowed: BTreeSet<GovernedRejectVariant>,
}

impl RejectPolicy {
    /// Fail-closed default: nothing is permitted.
    pub fn empty() -> Self {
        Self {
            version: 0,
            allowed: BTreeSet::new(),
        }
    }

    pub fn policy_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"urace-intake:reject_policy:v1");
        h.update(self.version.to_le_bytes());
        let count: u32 = self.allowed.len() as u32;
        h.update(count.to_le_bytes());
        for v in &self.allowed {
            h.update([v.tag()]);
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&h.finalize());
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RejectPolicyUpdate {
    pub new_version: u32,
    pub new_allowed: BTreeSet<GovernedRejectVariant>,
    /// Signatures over `update_hash()`, keyed by `GovernanceSigner.key_id`.
    pub signatures: BTreeMap<String, Vec<u8>>,
}

impl RejectPolicyUpdate {
    pub fn update_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"urace-intake:reject_policy_update:v1");
        h.update(self.new_version.to_le_bytes());
        let count: u32 = self.new_allowed.len() as u32;
        h.update(count.to_le_bytes());
        for v in &self.new_allowed {
            h.update([v.tag()]);
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&h.finalize());
        out
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum RejectPolicyError {
    #[error("stale version: got {got}, current {current}; must be current+1")]
    StaleVersion { got: u32, current: u32 },
    #[error("insufficient quorum: verified {verified}, required {required}")]
    InsufficientQuorum { verified: usize, required: usize },
    #[error("unknown signer: {0}")]
    UnknownSigner(String),
    #[error("invalid signature for signer {0}")]
    InvalidSignature(String),
}

#[derive(Debug)]
pub struct RejectPolicyGate {
    policy: RwLock<RejectPolicy>,
    governance_keys: Arc<Vec<GovernanceSigner>>,
    required_quorum: usize,
}

impl RejectPolicyGate {
    pub fn new(governance_keys: Vec<GovernanceSigner>, required_quorum: usize) -> Self {
        let qmax = governance_keys.len();
        let required_quorum = required_quorum.min(qmax).max(1);
        Self {
            policy: RwLock::new(RejectPolicy::empty()),
            governance_keys: Arc::new(governance_keys),
            required_quorum,
        }
    }

    pub fn current_version(&self) -> u32 {
        self.policy.read().version
    }

    pub fn snapshot(&self) -> RejectPolicy {
        self.policy.read().clone()
    }

    pub fn is_permitted(&self, variant: GovernedRejectVariant) -> bool {
        self.policy.read().allowed.contains(&variant)
    }

    pub fn classify(&self, reason: RejectReason) -> RejectRouting {
        let v = GovernedRejectVariant::from_reason(reason);
        if self.is_permitted(v) {
            RejectRouting::Surface
        } else {
            RejectRouting::EscalateToGovernance
        }
    }

    pub fn apply(&self, update: RejectPolicyUpdate) -> Result<(), RejectPolicyError> {
        let current = self.policy.read().version;
        if update.new_version != current + 1 {
            return Err(RejectPolicyError::StaleVersion {
                got: update.new_version,
                current,
            });
        }
        let hash = update.update_hash();

        let mut verified: BTreeSet<String> = BTreeSet::new();
        for (key_id, sig_bytes) in &update.signatures {
            let signer = self
                .governance_keys
                .iter()
                .find(|s| &s.key_id == key_id)
                .ok_or_else(|| RejectPolicyError::UnknownSigner(key_id.clone()))?;
            let sig = Signature::from_slice(sig_bytes)
                .map_err(|_| RejectPolicyError::InvalidSignature(key_id.clone()))?;
            signer
                .public_key
                .verify(&hash, &sig)
                .map_err(|_| RejectPolicyError::InvalidSignature(key_id.clone()))?;
            verified.insert(key_id.clone());
        }
        if verified.len() < self.required_quorum {
            return Err(RejectPolicyError::InsufficientQuorum {
                verified: verified.len(),
                required: self.required_quorum,
            });
        }

        let mut w = self.policy.write();
        w.version = update.new_version;
        w.allowed = update.new_allowed;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn mk_signer(id: &str) -> (SigningKey, GovernanceSigner) {
        let sk = SigningKey::from_bytes(&[id.len() as u8; 32]);
        let gs = GovernanceSigner {
            key_id: id.into(),
            public_key: sk.verifying_key(),
        };
        (sk, gs)
    }

    fn sign_update(sk: &SigningKey, hash: &[u8; 32]) -> Vec<u8> {
        sk.sign(hash).to_bytes().to_vec()
    }

    fn mk_update(ver: u32, allowed: &[GovernedRejectVariant]) -> RejectPolicyUpdate {
        RejectPolicyUpdate {
            new_version: ver,
            new_allowed: allowed.iter().copied().collect(),
            signatures: BTreeMap::new(),
        }
    }

    #[test]
    fn default_policy_rejects_every_variant() {
        let (_sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        assert_eq!(gate.current_version(), 0);
        for r in [
            RejectReason::CatalogMismatch,
            RejectReason::ScopeStraddle,
            RejectReason::UnknownVerb,
            RejectReason::DuplicateNonce,
        ] {
            assert_eq!(gate.classify(r), RejectRouting::EscalateToGovernance);
        }
    }

    #[test]
    fn apply_quorum_1_admits_variant() {
        let (sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u = mk_update(1, &[GovernedRejectVariant::ScopeStraddle]);
        let h = u.update_hash();
        u.signatures.insert("sig-a".into(), sign_update(&sk, &h));
        gate.apply(u).expect("ok");
        assert_eq!(gate.current_version(), 1);
        assert_eq!(
            gate.classify(RejectReason::ScopeStraddle),
            RejectRouting::Surface
        );
        assert_eq!(
            gate.classify(RejectReason::DuplicateNonce),
            RejectRouting::EscalateToGovernance
        );
    }

    #[test]
    fn stale_version_rejected() {
        let (sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u = mk_update(2, &[GovernedRejectVariant::ScopeStraddle]);
        let h = u.update_hash();
        u.signatures.insert("sig-a".into(), sign_update(&sk, &h));
        let err = gate.apply(u).unwrap_err();
        assert_eq!(
            err,
            RejectPolicyError::StaleVersion {
                got: 2,
                current: 0
            }
        );
    }

    #[test]
    fn missing_quorum_rejected() {
        let (_sk_a, gs_a) = mk_signer("sig-a");
        let (_sk_b, gs_b) = mk_signer("sig-b");
        let gate = RejectPolicyGate::new(vec![gs_a, gs_b], 2);
        let u = mk_update(1, &[GovernedRejectVariant::UnknownVerb]);
        let err = gate.apply(u).unwrap_err();
        assert_eq!(
            err,
            RejectPolicyError::InsufficientQuorum {
                verified: 0,
                required: 2,
            }
        );
    }

    #[test]
    fn unknown_signer_rejected() {
        let (sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u = mk_update(1, &[GovernedRejectVariant::BlockedVerb]);
        let h = u.update_hash();
        u.signatures.insert("ghost".into(), sign_update(&sk, &h));
        let err = gate.apply(u).unwrap_err();
        assert_eq!(err, RejectPolicyError::UnknownSigner("ghost".into()));
    }

    #[test]
    fn invalid_signature_rejected() {
        let (_sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u = mk_update(1, &[GovernedRejectVariant::DuplicateNonce]);
        u.signatures.insert("sig-a".into(), vec![0u8; 64]);
        let err = gate.apply(u).unwrap_err();
        assert_eq!(err, RejectPolicyError::InvalidSignature("sig-a".into()));
    }

    #[test]
    fn sequential_updates_bump_version() {
        let (sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u1 = mk_update(1, &[GovernedRejectVariant::ScopeStraddle]);
        let h1 = u1.update_hash();
        u1.signatures.insert("sig-a".into(), sign_update(&sk, &h1));
        gate.apply(u1).expect("ok");
        let mut u2 = mk_update(
            2,
            &[
                GovernedRejectVariant::ScopeStraddle,
                GovernedRejectVariant::UnknownVerb,
            ],
        );
        let h2 = u2.update_hash();
        u2.signatures.insert("sig-a".into(), sign_update(&sk, &h2));
        gate.apply(u2).expect("ok");
        assert_eq!(gate.current_version(), 2);
        assert_eq!(
            gate.classify(RejectReason::UnknownVerb),
            RejectRouting::Surface
        );
    }

    #[test]
    fn multi_quorum_applies_on_threshold() {
        let (sk_a, gs_a) = mk_signer("sig-a");
        let (sk_b, gs_b) = mk_signer("sig-b");
        let (_sk_c, gs_c) = mk_signer("sig-c");
        let gate = RejectPolicyGate::new(vec![gs_a, gs_b, gs_c], 2);
        let mut u = mk_update(
            1,
            &[
                GovernedRejectVariant::ScopeStraddle,
                GovernedRejectVariant::UnknownVerb,
            ],
        );
        let h = u.update_hash();
        u.signatures.insert("sig-a".into(), sign_update(&sk_a, &h));
        u.signatures.insert("sig-b".into(), sign_update(&sk_b, &h));
        gate.apply(u).expect("ok");
        assert_eq!(
            gate.classify(RejectReason::ScopeStraddle),
            RejectRouting::Surface
        );
        assert_eq!(
            gate.classify(RejectReason::UnknownVerb),
            RejectRouting::Surface
        );
        assert_eq!(
            gate.classify(RejectReason::BlockedVerb),
            RejectRouting::EscalateToGovernance
        );
    }

    #[test]
    fn snapshot_reflects_current_policy() {
        let (sk, gs) = mk_signer("sig-a");
        let gate = RejectPolicyGate::new(vec![gs], 1);
        let mut u = mk_update(
            1,
            &[
                GovernedRejectVariant::CatalogMismatch,
                GovernedRejectVariant::DryRunFailed,
            ],
        );
        let h = u.update_hash();
        u.signatures.insert("sig-a".into(), sign_update(&sk, &h));
        gate.apply(u).expect("ok");
        let s = gate.snapshot();
        assert_eq!(s.version, 1);
        assert_eq!(s.allowed.len(), 2);
    }

    #[test]
    fn hash_differs_on_content_change() {
        let p1 = RejectPolicy {
            version: 1,
            allowed: [GovernedRejectVariant::UnknownVerb].into_iter().collect(),
        };
        let p2 = RejectPolicy {
            version: 1,
            allowed: [GovernedRejectVariant::BlockedVerb].into_iter().collect(),
        };
        assert_ne!(p1.policy_hash(), p2.policy_hash());
    }

    #[test]
    fn hash_differs_on_version_change() {
        let p1 = RejectPolicy {
            version: 1,
            allowed: BTreeSet::new(),
        };
        let p2 = RejectPolicy {
            version: 2,
            allowed: BTreeSet::new(),
        };
        assert_ne!(p1.policy_hash(), p2.policy_hash());
    }
}
