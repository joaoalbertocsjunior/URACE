//! Fragment registry with equivalence discovery (COMP-3).
//!
//! `FragmentRegistry` stores fragments indexed by a deterministic SHA-256
//! fingerprint of their normalized `SemanticDescriptor`.  Registering a
//! fragment whose fingerprint already exists is an error; `find_equivalent`
//! returns all matching fragments by fingerprint.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use thiserror::Error;

use crate::capability_model::{Fragment, FragmentId, SemanticDescriptor};

// ── SemanticFingerprint ───────────────────────────────────────────────────────

/// A deterministic 32-byte SHA-256 fingerprint of a normalized SemanticDescriptor.
///
/// Normalization: sort `coordinates` and `contracts`, lowercase all fields,
/// then SHA-256 hash the canonical JSON representation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SemanticFingerprint(pub [u8; 32]);

impl SemanticFingerprint {
    /// Compute from a `SemanticDescriptor`.
    pub fn compute(descriptor: &SemanticDescriptor) -> Self {
        let mut coords = descriptor.coordinates.clone();
        coords.sort();
        coords.iter_mut().for_each(|s| *s = s.to_lowercase());

        let mut contracts = descriptor.contracts.clone();
        contracts.sort();
        contracts.iter_mut().for_each(|s| *s = s.to_lowercase());

        let canonical = serde_json::json!({
            "name": descriptor.name.to_lowercase(),
            "version": descriptor.version.to_lowercase(),
            "coordinates": coords,
            "contracts": contracts,
        });

        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let hash: [u8; 32] = Sha256::digest(&bytes).into();
        Self(hash)
    }

    /// Hex-encoded string representation.
    pub fn as_hex(&self) -> String {
        hex::encode(self.0)
    }
}

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
#[error("duplicate fragment: fingerprint {fingerprint} already registered as {existing_id}")]
pub struct DuplicateFragment {
    pub fingerprint: String,
    pub existing_id: FragmentId,
}

// ── FragmentRegistry ──────────────────────────────────────────────────────────

/// Registry mapping semantic fingerprints to registered fragments.
#[derive(Default)]
pub struct FragmentRegistry {
    /// fingerprint → fragment id
    fingerprint_index: HashMap<[u8; 32], FragmentId>,
    /// fragment id → fragment
    fragments: HashMap<FragmentId, Fragment>,
}

impl FragmentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a fragment.
    ///
    /// Returns `Err(DuplicateFragment)` if a fragment with the same semantic
    /// fingerprint already exists in the registry.
    pub fn register(&mut self, fragment: Fragment) -> Result<FragmentId, DuplicateFragment> {
        let fp = SemanticFingerprint::compute(&fragment.descriptor);
        if let Some(existing_id) = self.fingerprint_index.get(&fp.0) {
            return Err(DuplicateFragment {
                fingerprint: fp.as_hex(),
                existing_id: existing_id.clone(),
            });
        }
        let id = fragment.id.clone();
        self.fingerprint_index.insert(fp.0, id.clone());
        self.fragments.insert(id.clone(), fragment);
        Ok(id)
    }

    /// Find all fragments whose semantic fingerprint matches `descriptor`.
    ///
    /// Because fingerprints are unique in this registry this returns at most
    /// one entry; the return type is `Vec` to match the spec.
    pub fn find_equivalent(&self, descriptor: &SemanticDescriptor) -> Vec<FragmentId> {
        let fp = SemanticFingerprint::compute(descriptor);
        self.fingerprint_index
            .get(&fp.0)
            .cloned()
            .into_iter()
            .collect()
    }

    /// Look up a registered fragment by ID.
    pub fn get(&self, id: &FragmentId) -> Option<&Fragment> {
        self.fragments.get(id)
    }

    /// All registered fragment IDs.
    pub fn fragment_ids(&self) -> impl Iterator<Item = &FragmentId> {
        self.fragments.keys()
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::{Fragment, FragmentId, SemanticDescriptor};

    fn desc(name: &str, coords: &[&str], contracts: &[&str]) -> SemanticDescriptor {
        SemanticDescriptor {
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            coordinates: coords.iter().map(|s| s.to_string()).collect(),
            contracts: contracts.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn fragment(id: &str, descriptor: SemanticDescriptor) -> Fragment {
        Fragment {
            id: FragmentId::new(id),
            descriptor,
            content_hash: [0u8; 32],
            evidence: vec![],
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn register_and_find_equivalent() {
        let mut reg = FragmentRegistry::new();
        let d = desc("tokenize", &["text-processing"], &["input:String"]);
        let frag = fragment("f1", d.clone());
        let id = reg.register(frag).unwrap();
        assert_eq!(id, FragmentId::new("f1"));

        let results = reg.find_equivalent(&d);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0], FragmentId::new("f1"));
    }

    #[test]
    fn register_same_fragment_twice_returns_error() {
        let mut reg = FragmentRegistry::new();
        let d = desc("embed", &["nlp"], &["output:Vector"]);
        let f1 = fragment("dup-1", d.clone());
        let f2 = fragment("dup-2", d.clone());
        reg.register(f1).unwrap();
        let err = reg.register(f2).unwrap_err();
        assert_eq!(err.existing_id, FragmentId::new("dup-1"));
    }

    #[test]
    fn fingerprint_is_case_insensitive() {
        let d1 = desc("Tokenize", &["Text-Processing"], &["Input:String"]);
        let d2 = desc("tokenize", &["text-processing"], &["input:string"]);
        assert_eq!(
            SemanticFingerprint::compute(&d1),
            SemanticFingerprint::compute(&d2)
        );
    }

    #[test]
    fn fingerprint_sorted_coords() {
        // coord order must not affect fingerprint.
        let d1 = desc("tok", &["b", "a"], &["c"]);
        let d2 = desc("tok", &["a", "b"], &["c"]);
        assert_eq!(
            SemanticFingerprint::compute(&d1),
            SemanticFingerprint::compute(&d2)
        );
    }

    #[test]
    fn find_equivalent_returns_empty_for_unknown() {
        let reg = FragmentRegistry::new();
        let d = desc("unknown", &[], &[]);
        assert!(reg.find_equivalent(&d).is_empty());
    }

    #[test]
    fn fingerprint_as_hex_is_64_chars() {
        let d = desc("x", &[], &[]);
        let fp = SemanticFingerprint::compute(&d);
        assert_eq!(fp.as_hex().len(), 64);
    }
}
