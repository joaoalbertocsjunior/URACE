//! Bridge — authority-safe connector between two capability envelopes (Rule A).
//!
//! A `Bridge` connects two capability envelopes (`src`, `dst`) and declares a
//! bounded `authority_intersection` scope that cross-envelope flows may claim.
//! The construction invariant:
//!
//! ```text
//! bridge.authority_intersection ⊆ src.authority_scope ∩ dst.authority_scope
//! ```
//!
//! The composer treats a `Bridge` as a constituent of the composite — so the
//! upper bound on composite authority becomes:
//!
//! ```text
//! composed.authority ⊆ ⋃(constituents.authority) ∪ ⋃(bridges.authority_intersection)
//! ```
//!
//! This prevents a `Bridge` from acting as an authority-amplification bypass:
//! the intersection is bounded by both endpoints, so no scope can enter the
//! composite that is not already permitted by both envelopes it joins.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::capability_model::CapabilityId;

// ── Identifier ───────────────────────────────────────────────────────────────

/// Opaque bridge identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BridgeId(pub String);

impl BridgeId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl std::fmt::Display for BridgeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

// ── Error ────────────────────────────────────────────────────────────────────

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BridgeError {
    /// Bridge intersection would amplify authority beyond one of its endpoints.
    ///
    /// Carries the offending tags so callers / audit journals can pinpoint the
    /// exact scope that failed the subset check.
    #[error(
        "bridge intersection amplifies authority: {offending:?} \u{2284} src \u{2229} dst"
    )]
    AuthorityAmplification { offending: Vec<String> },

    /// Bridge connects an envelope to itself; forbidden so that self-loops
    /// cannot obscure the provenance of a scope tag.
    #[error("bridge endpoints must differ: src == dst == {0}")]
    SelfLoop(String),

    /// Duplicate `BridgeId` on insert into a `BridgeRegistry`.
    #[error("bridge id already registered: {0}")]
    DuplicateId(String),

    /// Bridge references an endpoint not present in the registry's view.
    #[error("endpoint not found: {0}")]
    EndpointNotFound(String),
}

// ── Bridge ───────────────────────────────────────────────────────────────────

/// Authority-bounded connector between two capability envelopes.
///
/// Fields are stored as `BTreeSet<String>` so enumeration is deterministic;
/// the `Composer` folds the intersections across all bridges into a single
/// union when validating composite authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bridge {
    pub id: BridgeId,
    pub src: CapabilityId,
    pub dst: CapabilityId,
    pub authority_intersection: BTreeSet<String>,
}

impl Bridge {
    /// Construct a `Bridge` and validate Rule A at construction time.
    ///
    /// Returns `Err` if:
    /// - `src == dst` (self-loop), or
    /// - any tag in `intersection` is absent from `src_scope ∩ dst_scope`.
    ///
    /// `src_scope` / `dst_scope` are the endpoint envelopes' authority scopes
    /// as of the moment the bridge is constructed; callers must pass the
    /// current snapshot. The returned `Bridge` carries the validated
    /// intersection — the composer never re-derives it.
    pub fn new(
        id: BridgeId,
        src: CapabilityId,
        dst: CapabilityId,
        src_scope: &BTreeSet<String>,
        dst_scope: &BTreeSet<String>,
        intersection: BTreeSet<String>,
    ) -> Result<Self, BridgeError> {
        if src == dst {
            return Err(BridgeError::SelfLoop(src.0));
        }
        let bounded: BTreeSet<&String> = src_scope.intersection(dst_scope).collect();
        let offending: Vec<String> = intersection
            .iter()
            .filter(|t| !bounded.contains(*t))
            .cloned()
            .collect();
        if !offending.is_empty() {
            return Err(BridgeError::AuthorityAmplification { offending });
        }
        Ok(Self {
            id,
            src,
            dst,
            authority_intersection: intersection,
        })
    }

    /// Return the bounded authority tags this bridge contributes to a composite.
    pub fn intersection(&self) -> &BTreeSet<String> {
        &self.authority_intersection
    }
}

// ── Registry ─────────────────────────────────────────────────────────────────

/// Append-only registry of validated bridges.
///
/// The registry stores `Bridge` records keyed by `BridgeId`; insertion
/// rejects duplicates so a bridge identity can never be silently redefined
/// after it has been consumed by a composition.
#[derive(Debug, Default)]
pub struct BridgeRegistry {
    bridges: HashMap<BridgeId, Bridge>,
}

impl BridgeRegistry {
    pub fn new() -> Self {
        Self {
            bridges: HashMap::new(),
        }
    }

    /// Register a validated bridge.
    ///
    /// Fail-closed on duplicate id so stale `BridgeId`s cannot replay a new
    /// intersection over an older composition.
    pub fn register(&mut self, bridge: Bridge) -> Result<(), BridgeError> {
        if self.bridges.contains_key(&bridge.id) {
            return Err(BridgeError::DuplicateId(bridge.id.0.clone()));
        }
        self.bridges.insert(bridge.id.clone(), bridge);
        Ok(())
    }

    pub fn get(&self, id: &BridgeId) -> Option<&Bridge> {
        self.bridges.get(id)
    }

    pub fn len(&self) -> usize {
        self.bridges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bridges.is_empty()
    }

    /// Union of `authority_intersection` across `ids` — the composer calls
    /// this when extending the constituent authority union per Rule A.
    ///
    /// Missing ids are fail-closed: the first unknown id aborts with
    /// `BridgeError::EndpointNotFound` carrying its string form.
    pub fn union(&self, ids: &[BridgeId]) -> Result<BTreeSet<String>, BridgeError> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        for id in ids {
            let b = self
                .bridges
                .get(id)
                .ok_or_else(|| BridgeError::EndpointNotFound(id.0.clone()))?;
            for tag in &b.authority_intersection {
                out.insert(tag.clone());
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(xs: &[&str]) -> BTreeSet<String> {
        xs.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn bridge_rejects_self_loop() {
        let cap = CapabilityId::new("c1");
        let err = Bridge::new(
            BridgeId::new("b1"),
            cap.clone(),
            cap.clone(),
            &s(&["read"]),
            &s(&["read"]),
            s(&["read"]),
        )
        .unwrap_err();
        assert!(matches!(err, BridgeError::SelfLoop(_)));
    }

    #[test]
    fn bridge_rejects_amplification_of_src() {
        let err = Bridge::new(
            BridgeId::new("b2"),
            CapabilityId::new("c_src"),
            CapabilityId::new("c_dst"),
            &s(&["read"]),
            &s(&["read", "write"]),
            s(&["write"]),
        )
        .unwrap_err();
        assert!(matches!(err, BridgeError::AuthorityAmplification { .. }));
    }

    #[test]
    fn bridge_rejects_amplification_of_dst() {
        let err = Bridge::new(
            BridgeId::new("b3"),
            CapabilityId::new("c_src"),
            CapabilityId::new("c_dst"),
            &s(&["read", "write"]),
            &s(&["read"]),
            s(&["write"]),
        )
        .unwrap_err();
        assert!(matches!(err, BridgeError::AuthorityAmplification { .. }));
    }

    #[test]
    fn bridge_accepts_intersection_subset() {
        let b = Bridge::new(
            BridgeId::new("b4"),
            CapabilityId::new("c_src"),
            CapabilityId::new("c_dst"),
            &s(&["read", "write", "admin"]),
            &s(&["read", "write"]),
            s(&["read"]),
        )
        .expect("valid bridge");
        assert_eq!(b.intersection(), &s(&["read"]));
    }

    #[test]
    fn registry_rejects_duplicate_id() {
        let mut reg = BridgeRegistry::new();
        let b = Bridge::new(
            BridgeId::new("b5"),
            CapabilityId::new("c_src"),
            CapabilityId::new("c_dst"),
            &s(&["read"]),
            &s(&["read"]),
            s(&["read"]),
        )
        .unwrap();
        reg.register(b.clone()).unwrap();
        let err = reg.register(b).unwrap_err();
        assert!(matches!(err, BridgeError::DuplicateId(_)));
    }

    #[test]
    fn registry_union_folds_intersections() {
        let mut reg = BridgeRegistry::new();
        let b1 = Bridge::new(
            BridgeId::new("b_u1"),
            CapabilityId::new("c_a"),
            CapabilityId::new("c_b"),
            &s(&["read", "write"]),
            &s(&["read", "write"]),
            s(&["read"]),
        )
        .unwrap();
        let b2 = Bridge::new(
            BridgeId::new("b_u2"),
            CapabilityId::new("c_a"),
            CapabilityId::new("c_c"),
            &s(&["read", "write"]),
            &s(&["write", "x"]),
            s(&["write"]),
        )
        .unwrap();
        reg.register(b1).unwrap();
        reg.register(b2).unwrap();
        let u = reg
            .union(&[BridgeId::new("b_u1"), BridgeId::new("b_u2")])
            .unwrap();
        assert_eq!(u, s(&["read", "write"]));
    }

    #[test]
    fn registry_union_rejects_unknown_id() {
        let reg = BridgeRegistry::new();
        let err = reg.union(&[BridgeId::new("missing")]).unwrap_err();
        assert!(matches!(err, BridgeError::EndpointNotFound(_)));
    }
}
