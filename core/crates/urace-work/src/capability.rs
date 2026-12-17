//! Capability entity model — WHAT can be accomplished, with lifecycle and semantic fingerprinting.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Unique capability identifier.
pub type CapabilityId = String;

/// A capability describes WHAT can be accomplished (not how).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capability {
    pub id: CapabilityId,
    pub name: String,
    pub description: String,
    /// Semantic descriptor — normalized representation for fingerprinting.
    pub semantic_descriptor: String,
    /// Current lifecycle state.
    pub state: CapabilityState,
    /// Formal contract: inputs/outputs/guarantees.
    pub contract: CapabilityContract,
    /// Known implementations.
    pub implementations: Vec<ImplementationRef>,
    /// Fragment IDs this capability decomposes into.
    pub fragments: Vec<CapabilityId>,
}

impl Capability {
    pub fn new(name: &str, description: &str) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            name: name.to_owned(),
            description: description.to_owned(),
            semantic_descriptor: name.to_lowercase().replace(' ', "_"),
            state: CapabilityState::Proposed,
            contract: CapabilityContract::default(),
            implementations: vec![],
            fragments: vec![],
        }
    }

    /// Semantic fingerprint: deterministic SHA-256 of normalized semantic_descriptor.
    pub fn semantic_fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let normalized = self.semantic_descriptor.trim().to_lowercase();
        hex::encode(Sha256::digest(normalized.as_bytes()))
    }

    /// Attempt a lifecycle state transition. Authority check is the caller's responsibility.
    pub fn transition(&mut self, to: CapabilityState) -> Result<(), LifecycleError> {
        let valid = matches!(
            (&self.state, &to),
            (CapabilityState::Proposed, CapabilityState::Validated)
                | (CapabilityState::Validated, CapabilityState::Accepted)
                | (CapabilityState::Accepted, CapabilityState::Published)
                | (CapabilityState::Published, CapabilityState::Deprecated)
                | (CapabilityState::Deprecated, CapabilityState::Archived)
        );
        if valid {
            self.state = to;
            Ok(())
        } else {
            Err(LifecycleError {
                from: self.state.clone(),
                to,
            })
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CapabilityState {
    Proposed,
    Validated,
    Accepted,
    Published,
    Deprecated,
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CapabilityContract {
    /// Input parameter types (name → type_descriptor).
    pub inputs: HashMap<String, String>,
    /// Output types (name → type_descriptor).
    pub outputs: HashMap<String, String>,
    /// Invariant guarantees as strings.
    pub guarantees: Vec<String>,
    /// Constraints on callers.
    pub constraints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImplementationRef {
    pub impl_id: String,
    pub language: String,
    pub executor: String,
    pub artifact_digest: String,
}

/// A fragment is a semantically meaningful, independently useful decomposed unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fragment {
    pub id: CapabilityId,
    pub parent_capability_id: CapabilityId,
    pub semantic_descriptor: String,
    pub contract: CapabilityContract,
    pub provenance: Vec<String>, // DSSE envelope IDs
    pub state: CapabilityState,
}

impl Fragment {
    pub fn semantic_fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let normalized = self.semantic_descriptor.trim().to_lowercase();
        hex::encode(Sha256::digest(normalized.as_bytes()))
    }
}

#[derive(Debug)]
pub struct LifecycleError {
    pub from: CapabilityState,
    pub to: CapabilityState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capability_id_uuid_v7() {
        let cap = Capability::new("test capability", "a test");
        // UUID v7 starts with a timestamp — just verify it parses as a valid UUID
        let parsed = uuid::Uuid::parse_str(&cap.id);
        assert!(parsed.is_ok(), "id should be a valid UUID");
        assert_eq!(parsed.unwrap().get_version_num(), 7);
    }

    #[test]
    fn test_semantic_fingerprint_deterministic() {
        let cap1 = Capability::new("code review", "reviews code");
        let mut cap2 = Capability::new("code review", "different description");
        // Same name → same semantic_descriptor → same fingerprint
        assert_eq!(cap1.semantic_fingerprint(), cap2.semantic_fingerprint());
        // Changing descriptor changes fingerprint
        cap2.semantic_descriptor = "other_thing".to_owned();
        assert_ne!(cap1.semantic_fingerprint(), cap2.semantic_fingerprint());
    }

    #[test]
    fn test_capability_lifecycle_valid_transitions() {
        let mut cap = Capability::new("x", "y");
        assert_eq!(cap.state, CapabilityState::Proposed);
        cap.transition(CapabilityState::Validated).unwrap();
        assert_eq!(cap.state, CapabilityState::Validated);
        cap.transition(CapabilityState::Accepted).unwrap();
        assert_eq!(cap.state, CapabilityState::Accepted);
        cap.transition(CapabilityState::Published).unwrap();
        assert_eq!(cap.state, CapabilityState::Published);
        cap.transition(CapabilityState::Deprecated).unwrap();
        assert_eq!(cap.state, CapabilityState::Deprecated);
        cap.transition(CapabilityState::Archived).unwrap();
        assert_eq!(cap.state, CapabilityState::Archived);
    }

    #[test]
    fn test_capability_lifecycle_invalid_transition() {
        let mut cap = Capability::new("x", "y");
        // Proposed → Published is not allowed
        let err = cap.transition(CapabilityState::Published);
        assert!(err.is_err());
        // State must remain unchanged after rejected transition
        assert_eq!(cap.state, CapabilityState::Proposed);
    }
}
