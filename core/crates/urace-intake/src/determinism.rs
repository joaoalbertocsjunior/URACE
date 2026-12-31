//! Phase 0d.17 — Determinism: policy pins, parse cache, ReparseDrift detector.
//!
//! LLM-backed parsers are non-deterministic by default: the same prompt can
//! yield different GoalSpecs across runs or models. For a protocol-level
//! gate, non-determinism is a protocol violation — two peers must derive the
//! same intent from the same prompt or audit replay breaks.
//!
//! Three layers combine here:
//!
//! 1. **`DeterminismPolicy`** — pins sampling to zero (`temperature_milli=0`,
//!    `top_p_milli=0`) and binds a `seed`. [`require_strict`] is fail-closed
//!    on any non-zero sampling.
//! 2. **`ParseCache`** — memoizes `(prompt_hash, catalog_hash, policy_hash)
//!    → GoalSpec`. Repeat admits hit the cache; a different GoalSpec under
//!    the same key is a collision and rejects.
//! 3. **`check_reparse_drift`** — runs the parser multiple times against the
//!    same prompt; if any two outputs differ byte-for-byte in canonical
//!    form, emits [`DeterminismError::ReparseDrift`].

use crate::goal_spec::GoalSpec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Milli-units let us express 0.0 exactly as `0`, and non-zero sampling
/// (if ever temporarily enabled in test harnesses) without floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterminismPolicy {
    pub temperature_milli: u32,
    pub top_p_milli: u32,
    pub seed: u64,
}

impl DeterminismPolicy {
    /// The only policy the protocol admits. Any non-zero sampling fails-closed.
    pub fn strict(seed: u64) -> Self {
        Self {
            temperature_milli: 0,
            top_p_milli: 0,
            seed,
        }
    }

    pub fn is_strict(&self) -> bool {
        self.temperature_milli == 0 && self.top_p_milli == 0
    }

    pub fn policy_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"determinism-policy-v1:");
        h.update(self.temperature_milli.to_be_bytes());
        h.update(self.top_p_milli.to_be_bytes());
        h.update(self.seed.to_be_bytes());
        h.finalize().into()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum DeterminismError {
    #[error("non-zero temperature_milli={0} — strict policy required")]
    NonZeroTemperature(u32),
    #[error("non-zero top_p_milli={0} — strict policy required")]
    NonZeroTopP(u32),
    #[error(
        "reparse drift: {reparse_count} reparses produced {distinct_outputs} distinct outputs"
    )]
    ReparseDrift {
        reparse_count: usize,
        distinct_outputs: usize,
    },
    #[error("cache key collision: same hash maps to two distinct GoalSpecs")]
    CacheKeyCollision,
    #[error("canonical serialization failed: {0}")]
    CanonicalSerFailed(String),
    #[error("cache capacity {capacity} exceeded")]
    CapacityExceeded { capacity: usize },
    #[error("empty reparse set — determinism requires at least 2 samples")]
    EmptyReparseSet,
}

/// Fail-closed on any non-zero sampling.
pub fn require_strict(p: &DeterminismPolicy) -> Result<(), DeterminismError> {
    if p.temperature_milli != 0 {
        return Err(DeterminismError::NonZeroTemperature(p.temperature_milli));
    }
    if p.top_p_milli != 0 {
        return Err(DeterminismError::NonZeroTopP(p.top_p_milli));
    }
    Ok(())
}

/// SHA-256 of `prompt || catalog_hash || policy_hash`. Deterministic.
pub fn cache_key(prompt: &str, catalog_hash: &str, policy: &DeterminismPolicy) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"parse-cache-v1:");
    h.update((prompt.len() as u64).to_be_bytes());
    h.update(prompt.as_bytes());
    h.update((catalog_hash.len() as u64).to_be_bytes());
    h.update(catalog_hash.as_bytes());
    h.update(policy.policy_hash());
    h.finalize().into()
}

#[derive(Debug)]
pub struct ParseCache {
    entries: BTreeMap<[u8; 32], GoalSpec>,
    capacity: usize,
}

impl ParseCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            capacity,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn lookup(&self, key: &[u8; 32]) -> Option<&GoalSpec> {
        self.entries.get(key)
    }

    pub fn insert(&mut self, key: [u8; 32], goal: GoalSpec) -> Result<(), DeterminismError> {
        if let Some(existing) = self.entries.get(&key) {
            if canonical_bytes(existing)? != canonical_bytes(&goal)? {
                return Err(DeterminismError::CacheKeyCollision);
            }
            return Ok(());
        }
        if self.entries.len() >= self.capacity {
            return Err(DeterminismError::CapacityExceeded {
                capacity: self.capacity,
            });
        }
        self.entries.insert(key, goal);
        Ok(())
    }
}

/// Reject if any pair of outputs disagrees in canonical form.
pub fn check_reparse_drift(outputs: &[GoalSpec]) -> Result<(), DeterminismError> {
    if outputs.len() < 2 {
        return Err(DeterminismError::EmptyReparseSet);
    }
    let first = canonical_bytes(&outputs[0])?;
    let mut distinct: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
    distinct.insert(first.clone());
    for g in &outputs[1..] {
        distinct.insert(canonical_bytes(g)?);
    }
    if distinct.len() > 1 {
        return Err(DeterminismError::ReparseDrift {
            reparse_count: outputs.len(),
            distinct_outputs: distinct.len(),
        });
    }
    Ok(())
}

fn canonical_bytes(g: &GoalSpec) -> Result<Vec<u8>, DeterminismError> {
    serde_json::to_vec(g).map_err(|e| DeterminismError::CanonicalSerFailed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};
    use std::collections::BTreeMap;

    fn goal(title: &str) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb: VerbId::AuthorityResolve,
            scope: "implementation".into(),
            title: title.into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn strict_policy_is_strict() {
        let p = DeterminismPolicy::strict(42);
        assert!(p.is_strict());
        require_strict(&p).expect("ok");
    }

    #[test]
    fn non_zero_temperature_rejected() {
        let p = DeterminismPolicy {
            temperature_milli: 100,
            top_p_milli: 0,
            seed: 0,
        };
        assert_eq!(require_strict(&p), Err(DeterminismError::NonZeroTemperature(100)));
    }

    #[test]
    fn non_zero_top_p_rejected() {
        let p = DeterminismPolicy {
            temperature_milli: 0,
            top_p_milli: 500,
            seed: 0,
        };
        assert_eq!(require_strict(&p), Err(DeterminismError::NonZeroTopP(500)));
    }

    #[test]
    fn policy_hash_depends_on_seed() {
        let a = DeterminismPolicy::strict(1);
        let b = DeterminismPolicy::strict(2);
        assert_ne!(a.policy_hash(), b.policy_hash());
    }

    #[test]
    fn cache_key_is_stable_across_calls() {
        let p = DeterminismPolicy::strict(0);
        let a = cache_key("mint 10 UCR", "cat", &p);
        let b = cache_key("mint 10 UCR", "cat", &p);
        assert_eq!(a, b);
    }

    #[test]
    fn cache_key_changes_with_prompt() {
        let p = DeterminismPolicy::strict(0);
        let a = cache_key("mint 10 UCR", "cat", &p);
        let b = cache_key("mint 11 UCR", "cat", &p);
        assert_ne!(a, b);
    }

    #[test]
    fn cache_roundtrip_returns_same_goal() {
        let mut c = ParseCache::new(4);
        let p = DeterminismPolicy::strict(0);
        let k = cache_key("x", "cat", &p);
        c.insert(k, goal("t")).expect("ok");
        assert_eq!(c.lookup(&k).map(|g| g.title.clone()), Some("t".into()));
    }

    #[test]
    fn cache_idempotent_on_same_value() {
        let mut c = ParseCache::new(4);
        let p = DeterminismPolicy::strict(0);
        let k = cache_key("x", "cat", &p);
        c.insert(k, goal("t")).expect("first");
        c.insert(k, goal("t")).expect("idempotent second");
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn cache_collision_detected() {
        let mut c = ParseCache::new(4);
        let p = DeterminismPolicy::strict(0);
        let k = cache_key("x", "cat", &p);
        c.insert(k, goal("alpha")).expect("ok");
        let err = c.insert(k, goal("beta")).unwrap_err();
        assert_eq!(err, DeterminismError::CacheKeyCollision);
    }

    #[test]
    fn cache_capacity_enforced() {
        let mut c = ParseCache::new(1);
        let p = DeterminismPolicy::strict(0);
        c.insert(cache_key("a", "cat", &p), goal("a")).expect("ok");
        let err = c.insert(cache_key("b", "cat", &p), goal("b")).unwrap_err();
        assert_eq!(
            err,
            DeterminismError::CapacityExceeded { capacity: 1 }
        );
    }

    #[test]
    fn reparse_drift_accepts_identical_outputs() {
        check_reparse_drift(&[goal("t"), goal("t"), goal("t")]).expect("no drift");
    }

    #[test]
    fn reparse_drift_detects_divergence() {
        let err = check_reparse_drift(&[goal("t"), goal("u")]).unwrap_err();
        assert!(matches!(err, DeterminismError::ReparseDrift { .. }));
    }

    #[test]
    fn reparse_drift_rejects_single_sample() {
        let err = check_reparse_drift(&[goal("t")]).unwrap_err();
        assert_eq!(err, DeterminismError::EmptyReparseSet);
    }
}
