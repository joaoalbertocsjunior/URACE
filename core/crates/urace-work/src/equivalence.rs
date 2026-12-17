//! Equivalence discovery and invalidation propagation for capabilities.

use std::collections::HashMap;

use crate::capability::{Capability, CapabilityId};

/// Tracks semantic fingerprints and finds equivalent capabilities.
pub struct EquivalenceIndex {
    /// fingerprint → list of CapabilityIds with that fingerprint
    index: HashMap<String, Vec<CapabilityId>>,
}

impl EquivalenceIndex {
    pub fn new() -> Self {
        Self {
            index: HashMap::new(),
        }
    }

    pub fn index_capability(&mut self, cap: &Capability) {
        let fp = cap.semantic_fingerprint();
        self.index.entry(fp).or_default().push(cap.id.clone());
    }

    /// Return all capabilities with the same semantic fingerprint (potential duplicates).
    pub fn find_equivalents(&self, cap: &Capability) -> Vec<CapabilityId> {
        let fp = cap.semantic_fingerprint();
        self.index
            .get(&fp)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|id| *id != cap.id)
            .collect()
    }

    /// Check if a capability is a duplicate of an existing one.
    pub fn is_duplicate(&self, cap: &Capability) -> bool {
        let fp = cap.semantic_fingerprint();
        self.index
            .get(&fp)
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }
}

impl Default for EquivalenceIndex {
    fn default() -> Self {
        Self::new()
    }
}

/// Invalidation propagation: when a capability is invalidated,
/// collect all dependent capability IDs.
pub fn collect_dependents(
    invalidated_id: &CapabilityId,
    dependency_edges: &[(CapabilityId, CapabilityId)], // (from, to) = from depends on to
) -> Vec<CapabilityId> {
    // A depends on B: edge (A, B). If B is invalidated, A must be re-validated.
    dependency_edges
        .iter()
        .filter(|(_, to)| to == invalidated_id)
        .map(|(from, _)| from.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Capability;

    #[test]
    fn test_equivalence_finds_same_fingerprint() {
        let mut idx = EquivalenceIndex::new();
        let cap1 = Capability::new("translate_text", "translates");
        let cap2 = Capability::new("translate_text", "also translates");
        idx.index_capability(&cap1);
        // cap2 has same descriptor → same fingerprint
        let equivalents = idx.find_equivalents(&cap2);
        assert!(
            equivalents.contains(&cap1.id),
            "cap1 should be found as equivalent to cap2"
        );
    }

    #[test]
    fn test_invalidation_propagates_to_dependents() {
        let id_a = "cap_a".to_owned();
        let id_b = "cap_b".to_owned();
        let id_c = "cap_c".to_owned();
        // A depends on B, C depends on B
        let edges = vec![
            (id_a.clone(), id_b.clone()),
            (id_c.clone(), id_b.clone()),
        ];
        let dependents = collect_dependents(&id_b, &edges);
        assert!(dependents.contains(&id_a));
        assert!(dependents.contains(&id_c));
        assert_eq!(dependents.len(), 2);
    }

    #[test]
    fn test_non_duplicate_accepted() {
        let mut idx = EquivalenceIndex::new();
        let cap1 = Capability::new("summarize_text", "summarizes");
        let cap2 = Capability::new("translate_text", "translates");
        idx.index_capability(&cap1);
        // Different descriptors — cap2 is not a duplicate
        assert!(!idx.is_duplicate(&cap2));
    }
}
