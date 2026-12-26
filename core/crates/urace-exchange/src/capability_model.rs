//! Capability entity model — formal semantic identity and lifecycle types (COMP-1).

use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

// ── Newtypes ──────────────────────────────────────────────────────────────────

/// Opaque capability identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CapabilityId(pub String);

impl CapabilityId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl std::fmt::Display for CapabilityId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Opaque fragment identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FragmentId(pub String);

impl FragmentId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

impl std::fmt::Display for FragmentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

// ── SemanticDescriptor ────────────────────────────────────────────────────────

/// Formal semantic identity of a capability or fragment.
///
/// Fields are sorted and lowercased when hashing to ensure deterministic fingerprints.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SemanticDescriptor {
    pub name: String,
    pub version: String,
    /// Semantic coordinates, e.g. ["text-processing", "tokenization"].
    pub coordinates: Vec<String>,
    /// Formal contracts this capability satisfies, e.g. ["input:String", "output:Token"].
    pub contracts: Vec<String>,
}

// ── Fragment ──────────────────────────────────────────────────────────────────

/// Minimal independently-deployable semantic unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fragment {
    pub id: FragmentId,
    pub descriptor: SemanticDescriptor,
    /// SHA-256 content hash of the fragment's implementation artifact.
    pub content_hash: [u8; 32],
    /// Evidence strings supporting this fragment (attestation hashes, peer IDs, etc.).
    pub evidence: Vec<String>,
    /// Dual-rail scope tag. Composition taints to `max()` of constituent scopes.
    #[serde(default)]
    pub economy_scope: EconomyScope,
}

// ── CapabilityLifecycle ───────────────────────────────────────────────────────

/// Lifecycle state machine for a Capability.
///
/// Valid transitions:
/// `Proposed → Validated → Accepted → Published → Deprecated → Archived`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityLifecycle {
    Proposed,
    Validated,
    Accepted,
    Published,
    Deprecated,
    Archived,
}

// ── Capability ────────────────────────────────────────────────────────────────

/// Composed unit of functionality with lifecycle state and fragment references.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capability {
    pub id: CapabilityId,
    pub descriptor: SemanticDescriptor,
    pub lifecycle: CapabilityLifecycle,
    /// Ordered list of constituent FragmentIds.
    pub fragments: Vec<FragmentId>,
    /// Opaque reference to the authority that governs this capability.
    pub authority_ref: String,
}

// ── DependencyEdge ────────────────────────────────────────────────────────────

/// Edge metadata in the composition dependency graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyEdge {
    /// Contract strings that must be present on the target fragment.
    pub required_contracts: Vec<String>,
    /// Minimum assurance level (0 = none, 255 = highest).
    pub min_assurance: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_id_display() {
        let id = CapabilityId::new("cap-abc");
        assert_eq!(id.to_string(), "cap-abc");
    }

    #[test]
    fn fragment_id_display() {
        let id = FragmentId::new("frag-xyz");
        assert_eq!(id.to_string(), "frag-xyz");
    }

    #[test]
    fn semantic_descriptor_default() {
        let d = SemanticDescriptor::default();
        assert!(d.name.is_empty());
        assert!(d.coordinates.is_empty());
        assert!(d.contracts.is_empty());
    }

    #[test]
    fn capability_lifecycle_proposed_is_default_state() {
        let cap = Capability {
            id: CapabilityId::new("c1"),
            descriptor: SemanticDescriptor::default(),
            lifecycle: CapabilityLifecycle::Proposed,
            fragments: vec![],
            authority_ref: "auth-1".to_owned(),
        };
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Proposed);
    }

    #[test]
    fn fragment_construction() {
        let frag = Fragment {
            id: FragmentId::new("f1"),
            descriptor: SemanticDescriptor {
                name: "tokenize".to_owned(),
                version: "1.0.0".to_owned(),
                coordinates: vec!["text-processing".to_owned()],
                contracts: vec!["input:String".to_owned()],
            },
            content_hash: [0u8; 32],
            evidence: vec!["peer-123".to_owned()],
            economy_scope: EconomyScope::default(),
        };
        assert_eq!(frag.descriptor.name, "tokenize");
        assert_eq!(frag.evidence.len(), 1);
    }
}
