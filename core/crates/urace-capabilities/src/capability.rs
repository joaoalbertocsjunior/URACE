//! Domain types: Capability, Fragment, SemanticDescriptor, CapabilityContract, Composition.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use urace_types::{EconomyScope, SourceProvenance};

/// Lifecycle states for a capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityState {
    Proposed,
    Validated,
    Accepted,
    Published,
    Deprecated,
    Archived,
}

/// A formal capability — what can be accomplished, independent of implementation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capability {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub semantic_descriptor: SemanticDescriptor,
    pub contract: CapabilityContract,
    pub state: CapabilityState,
    /// Constituent Fragment IDs.
    pub fragment_ids: Vec<String>,
    pub implementation_ids: Vec<String>,
    /// B1: dual-rail scope tag. Composed capabilities inherit `max()` across fragments.
    #[serde(default)]
    pub economy_scope: EconomyScope,
    /// E1: source-provenance taint. Legacy records default to `MintedFree`.
    /// Composed capabilities inherit `taint_max()` across fragments.
    #[serde(default)]
    pub source_provenance: SourceProvenance,
}

impl Capability {
    pub fn new(name: &str, version: &str, description: &str) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            name: name.to_owned(),
            version: version.to_owned(),
            description: description.to_owned(),
            semantic_descriptor: SemanticDescriptor::default(),
            contract: CapabilityContract::default(),
            state: CapabilityState::Proposed,
            fragment_ids: vec![],
            implementation_ids: vec![],
            economy_scope: EconomyScope::default(),
            source_provenance: SourceProvenance::default(),
        }
    }

    /// SHA-256 fingerprint of the semantic descriptor (content-addressed dedup).
    pub fn semantic_fingerprint(&self) -> String {
        use sha2::Digest;
        let canonical =
            serde_json::to_string(&self.semantic_descriptor).unwrap_or_default();
        format!(
            "sha256:{}",
            hex::encode(sha2::Sha256::digest(canonical.as_bytes()))
        )
    }
}

/// A semantically meaningful, independently useful unit of a capability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fragment {
    pub id: String,
    pub capability_id: String,
    pub name: String,
    pub semantic_descriptor: SemanticDescriptor,
    pub contract: CapabilityContract,
    /// True when further decomposition would lose semantic meaning.
    pub is_minimal: bool,
    /// B1: dual-rail scope tag. Fragments retain their scope through composition;
    /// composed parents taint to `max()` of constituent fragments (see A4).
    #[serde(default)]
    pub economy_scope: EconomyScope,
    /// E1: source-provenance taint. Fragments carry their own provenance;
    /// composed parents inherit `taint_max()` across constituent fragments.
    #[serde(default)]
    pub source_provenance: SourceProvenance,
}

impl Fragment {
    pub fn new(capability_id: &str, name: &str) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            capability_id: capability_id.to_owned(),
            name: name.to_owned(),
            semantic_descriptor: SemanticDescriptor::default(),
            contract: CapabilityContract::default(),
            is_minimal: false,
            economy_scope: EconomyScope::default(),
            source_provenance: SourceProvenance::default(),
        }
    }

    pub fn semantic_fingerprint(&self) -> String {
        use sha2::Digest;
        let canonical =
            serde_json::to_string(&self.semantic_descriptor).unwrap_or_default();
        format!(
            "sha256:{}",
            hex::encode(sha2::Sha256::digest(canonical.as_bytes()))
        )
    }
}

/// Formal semantic description of a capability or fragment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SemanticDescriptor {
    /// High-level domain, e.g. "text-processing".
    pub domain: String,
    /// Specific function, e.g. "tokenize". Use "->" to express pipeline composition.
    pub function: String,
    pub input_types: Vec<String>,
    pub output_types: Vec<String>,
    pub constraints: HashMap<String, String>,
    pub tags: Vec<String>,
}

/// Formal input/output contract for a capability or fragment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CapabilityContract {
    pub inputs: Vec<ContractParam>,
    pub outputs: Vec<ContractParam>,
    pub guarantees: Vec<String>,
    pub constraints: Vec<String>,
}

/// A single typed parameter in a contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractParam {
    pub name: String,
    pub type_name: String,
    pub required: bool,
}

/// Edge kind in the capability dependency graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DependencyKind {
    RequiredInput,
    OptionalInput,
    Extends,
    ComposedFrom,
}

/// A validated composition of two or more capabilities.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Composition {
    pub id: String,
    pub name: String,
    /// Ordered capability IDs that make up this composition.
    pub component_ids: Vec<String>,
    pub semantic_descriptor: SemanticDescriptor,
    pub is_valid: bool,
    pub validation_errors: Vec<String>,
    /// E1: derived source-provenance — `taint_max()` of component capabilities.
    #[serde(default)]
    pub source_provenance: SourceProvenance,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capability_new_has_uuid_v7_id() {
        let cap = Capability::new("test", "1.0.0", "desc");
        // UUID v7 string is 36 chars (8-4-4-4-12 with hyphens)
        assert_eq!(cap.id.len(), 36);
        // version nibble of UUID v7 is '7'
        assert_eq!(&cap.id[14..15], "7");
    }

    #[test]
    fn test_semantic_fingerprint_deterministic() {
        let mut cap1 = Capability::new("a", "1.0.0", "d");
        cap1.semantic_descriptor.domain = "text".to_owned();
        cap1.semantic_descriptor.function = "tokenize".to_owned();

        let mut cap2 = Capability::new("b", "2.0.0", "e");
        cap2.semantic_descriptor.domain = "text".to_owned();
        cap2.semantic_descriptor.function = "tokenize".to_owned();

        assert_eq!(cap1.semantic_fingerprint(), cap2.semantic_fingerprint());
    }

    #[test]
    fn test_semantic_fingerprint_differs_on_change() {
        let mut cap1 = Capability::new("a", "1.0.0", "d");
        cap1.semantic_descriptor.function = "tokenize".to_owned();

        let mut cap2 = Capability::new("a", "1.0.0", "d");
        cap2.semantic_descriptor.function = "classify".to_owned();

        assert_ne!(cap1.semantic_fingerprint(), cap2.semantic_fingerprint());
    }
}
