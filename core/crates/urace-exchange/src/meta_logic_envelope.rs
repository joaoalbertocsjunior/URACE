//! `MetaLogicEnvelope` — immutable size-classed wrapper around a capability.
//!
//! Every capability minted into the exchange is enveloped once. The envelope's
//! `size_class` is immutable for the envelope's lifetime: class promotion in
//! `SizeClassRegistry` applies only to NEW mints, never to existing envelopes.
//! Downstream records (purchases, deliveries) bind the envelope's class at the
//! moment the record is created so cross-class substitution is detectable.
//!
//! Rule E of the six-integration rules: delivery and purchase records must
//! carry the envelope's class as of binding time.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::capability_model::CapabilityId;
use urace_types::SizeClass;

/// Opaque envelope identifier. Distinct namespace from `CapabilityId`
/// so a single capability can be wrapped in multiple envelopes
/// (for example, a re-mint at a higher size class).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EnvelopeId(pub String);

impl EnvelopeId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl std::fmt::Display for EnvelopeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Envelope construction errors.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EnvelopeError {
    #[error("envelope id is empty")]
    EmptyId,
    #[error("envelope authority scope is empty")]
    EmptyAuthorityScope,
}

/// Immutable size-classed wrapper. Once constructed, no field changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaLogicEnvelope {
    id: EnvelopeId,
    capability: CapabilityId,
    size_class: SizeClass,
    authority_scope: BTreeSet<String>,
    created_at_ms: i64,
}

impl MetaLogicEnvelope {
    /// Mint a new envelope. The `size_class` is captured verbatim and never
    /// mutates for this envelope id. Authority scope must be non-empty — a
    /// capability with no authority is not representable (fail-closed).
    pub fn new(
        id: EnvelopeId,
        capability: CapabilityId,
        size_class: SizeClass,
        authority_scope: BTreeSet<String>,
        created_at_ms: i64,
    ) -> Result<Self, EnvelopeError> {
        if id.0.is_empty() {
            return Err(EnvelopeError::EmptyId);
        }
        if authority_scope.is_empty() {
            return Err(EnvelopeError::EmptyAuthorityScope);
        }
        Ok(Self {
            id,
            capability,
            size_class,
            authority_scope,
            created_at_ms,
        })
    }

    pub fn id(&self) -> &EnvelopeId {
        &self.id
    }

    pub fn capability(&self) -> &CapabilityId {
        &self.capability
    }

    /// Immutable size class captured at mint time.
    pub fn size_class(&self) -> SizeClass {
        self.size_class
    }

    pub fn authority_scope(&self) -> &BTreeSet<String> {
        &self.authority_scope
    }

    pub fn created_at_ms(&self) -> i64 {
        self.created_at_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(tags: &[&str]) -> BTreeSet<String> {
        tags.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn construct_round_trip() {
        let env = MetaLogicEnvelope::new(
            EnvelopeId::new("env-1"),
            CapabilityId::new("cap-1"),
            SizeClass::Medium,
            scope(&["net.read"]),
            1_000,
        )
        .unwrap();
        assert_eq!(env.size_class(), SizeClass::Medium);
        assert_eq!(env.capability(), &CapabilityId::new("cap-1"));
        assert_eq!(env.created_at_ms(), 1_000);
    }

    #[test]
    fn empty_id_rejected() {
        let err = MetaLogicEnvelope::new(
            EnvelopeId::new(""),
            CapabilityId::new("cap"),
            SizeClass::Micro,
            scope(&["x"]),
            0,
        )
        .unwrap_err();
        assert_eq!(err, EnvelopeError::EmptyId);
    }

    #[test]
    fn empty_authority_rejected() {
        let err = MetaLogicEnvelope::new(
            EnvelopeId::new("env"),
            CapabilityId::new("cap"),
            SizeClass::Micro,
            BTreeSet::new(),
            0,
        )
        .unwrap_err();
        assert_eq!(err, EnvelopeError::EmptyAuthorityScope);
    }

    #[test]
    fn size_class_is_immutable_after_mint() {
        let env = MetaLogicEnvelope::new(
            EnvelopeId::new("env-x"),
            CapabilityId::new("cap-x"),
            SizeClass::Small,
            scope(&["t"]),
            7,
        )
        .unwrap();
        // No setter — the only way to change class is to mint a new envelope.
        let cloned = env.clone();
        assert_eq!(cloned.size_class(), SizeClass::Small);
        assert_eq!(cloned.id(), env.id());
    }

    #[test]
    fn serde_round_trip_preserves_class() {
        let env = MetaLogicEnvelope::new(
            EnvelopeId::new("env-s"),
            CapabilityId::new("cap-s"),
            SizeClass::XLarge,
            scope(&["a", "b"]),
            42,
        )
        .unwrap();
        let s = serde_json::to_string(&env).unwrap();
        let back: MetaLogicEnvelope = serde_json::from_str(&s).unwrap();
        assert_eq!(back, env);
        assert!(s.contains("\"x_large\""));
    }
}
