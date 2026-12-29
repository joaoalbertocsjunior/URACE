//! Semantic composition engine — dependency graph, topological ordering, contract validation.

use petgraph::algo::toposort;
use petgraph::graph::{DiGraph, NodeIndex};
use std::collections::HashMap;

use crate::capability::{Capability, CapabilityContract, CapabilityId};

/// Edge label in the dependency graph.
#[derive(Debug, Clone)]
pub struct DependencyEdge {
    pub required_contract_match: bool,
}

/// The semantic composition engine.
pub struct CompositionEngine {
    /// Dependency graph: directed edge A→B means A depends on B.
    graph: DiGraph<CapabilityId, DependencyEdge>,
    /// Map from CapabilityId to its NodeIndex.
    nodes: HashMap<CapabilityId, NodeIndex>,
    /// All known capabilities.
    capabilities: HashMap<CapabilityId, Capability>,
    /// Semantic fingerprint → CapabilityId (for duplicate detection).
    fingerprint_index: HashMap<String, CapabilityId>,
    /// IDs of force-deprecated capabilities — compositions containing these are invalid.
    deprecated_ids: std::collections::HashSet<CapabilityId>,
}

impl CompositionEngine {
    pub fn new() -> Self {
        Self {
            graph: DiGraph::new(),
            nodes: HashMap::new(),
            capabilities: HashMap::new(),
            fingerprint_index: HashMap::new(),
            deprecated_ids: std::collections::HashSet::new(),
        }
    }

    /// Mark `id` as force-deprecated so any composition containing it emits a gap.
    pub fn mark_deprecated(&mut self, id: CapabilityId) {
        self.deprecated_ids.insert(id);
    }

    /// Validate that none of `parts` is force-deprecated.
    ///
    /// Returns the first deprecated constituent found, or `Ok(())` if all parts
    /// are active. Callers must call this before composing capabilities so that
    /// a gap detection event can be emitted for the stale composition.
    pub fn validate_no_deprecated_constituent(
        &self,
        parts: &[CapabilityId],
    ) -> Result<(), CompositionError> {
        for part_id in parts {
            if self.deprecated_ids.contains(part_id) {
                return Err(CompositionError::DeprecatedConstituent(part_id.clone()));
            }
        }
        Ok(())
    }

    /// Register a capability. Returns Err if semantic fingerprint already exists (COMP-3 duplicate detection).
    pub fn register(&mut self, cap: Capability) -> Result<(), CompositionError> {
        let fp = cap.semantic_fingerprint();
        if let Some(existing_id) = self.fingerprint_index.get(&fp) {
            return Err(CompositionError::DuplicateSemanticFingerprint {
                new_id: cap.id.clone(),
                existing_id: existing_id.clone(),
                fingerprint: fp,
            });
        }
        let node = self.graph.add_node(cap.id.clone());
        self.nodes.insert(cap.id.clone(), node);
        self.fingerprint_index.insert(fp, cap.id.clone());
        self.capabilities.insert(cap.id.clone(), cap);
        Ok(())
    }

    /// Add a dependency: `from` depends on `to`.
    pub fn add_dependency(
        &mut self,
        from: &CapabilityId,
        to: &CapabilityId,
    ) -> Result<(), CompositionError> {
        let from_node = self
            .nodes
            .get(from)
            .copied()
            .ok_or_else(|| CompositionError::UnknownCapability(from.clone()))?;
        let to_node = self
            .nodes
            .get(to)
            .copied()
            .ok_or_else(|| CompositionError::UnknownCapability(to.clone()))?;
        self.graph.add_edge(
            from_node,
            to_node,
            DependencyEdge {
                required_contract_match: true,
            },
        );
        Ok(())
    }

    /// Topological ordering of all capabilities (dependency order).
    /// Returns capabilities ordered so that dependencies come before dependents —
    /// i.e. if A depends on B, B appears before A.
    /// Returns Err if the graph has a cycle.
    pub fn topological_order(&self) -> Result<Vec<CapabilityId>, CompositionError> {
        // petgraph toposort on a directed graph where A→B (A depends on B) returns
        // A before B.  We reverse so that dependencies (leaves) come first.
        toposort(&self.graph, None)
            .map(|indices| {
                indices
                    .iter()
                    .rev()
                    .map(|&i| self.graph[i].clone())
                    .collect()
            })
            .map_err(|_| CompositionError::CyclicDependency)
    }

    /// Validate that composing `parts` produces a capability satisfying `target_contract`.
    /// Basic check: all required outputs of target are covered by outputs of parts.
    pub fn validate_composition(
        &self,
        parts: &[CapabilityId],
        target_contract: &CapabilityContract,
    ) -> Result<(), CompositionError> {
        let mut available_outputs: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        for part_id in parts {
            let cap = self
                .capabilities
                .get(part_id)
                .ok_or_else(|| CompositionError::UnknownCapability(part_id.clone()))?;
            for output_name in cap.contract.outputs.keys() {
                available_outputs.insert(output_name.clone());
            }
        }
        for required_output in target_contract.outputs.keys() {
            if !available_outputs.contains(required_output) {
                return Err(CompositionError::IncompatibleContracts {
                    missing: required_output.clone(),
                });
            }
        }
        Ok(())
    }

    /// Detect gaps: return capability IDs that are depended on but not registered.
    pub fn detect_gaps(&self) -> Vec<CapabilityId> {
        let mut gaps = vec![];
        for edge in self.graph.edge_indices() {
            let (_, target) = self.graph.edge_endpoints(edge).unwrap();
            let target_id = &self.graph[target];
            if !self.capabilities.contains_key(target_id) {
                gaps.push(target_id.clone());
            }
        }
        gaps
    }

    pub fn get_capability(&self, id: &CapabilityId) -> Option<&Capability> {
        self.capabilities.get(id)
    }

    pub fn capability_count(&self) -> usize {
        self.capabilities.len()
    }
}

impl Default for CompositionEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, PartialEq)]
pub enum CompositionError {
    UnknownCapability(CapabilityId),
    DuplicateSemanticFingerprint {
        new_id: String,
        existing_id: String,
        fingerprint: String,
    },
    CyclicDependency,
    IncompatibleContracts {
        missing: String,
    },
    /// A constituent capability has been force-deprecated; the composition is invalid.
    DeprecatedConstituent(CapabilityId),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capability, CapabilityContract};

    fn make_cap(name: &str) -> Capability {
        Capability::new(name, "test")
    }

    #[test]
    fn test_register_capability() {
        let mut engine = CompositionEngine::new();
        let cap = make_cap("parse_input");
        engine.register(cap).unwrap();
        assert_eq!(engine.capability_count(), 1);
    }

    #[test]
    fn test_duplicate_fingerprint_rejected() {
        let mut engine = CompositionEngine::new();
        let cap1 = make_cap("parse_input");
        let cap2 = make_cap("parse_input"); // same name → same fingerprint
        engine.register(cap1).unwrap();
        let err = engine.register(cap2);
        assert!(matches!(
            err,
            Err(CompositionError::DuplicateSemanticFingerprint { .. })
        ));
    }

    #[test]
    fn test_topological_order_respects_dependencies() {
        let mut engine = CompositionEngine::new();
        let cap_a = make_cap("step_a");
        let cap_b = make_cap("step_b");
        let id_a = cap_a.id.clone();
        let id_b = cap_b.id.clone();
        engine.register(cap_a).unwrap();
        engine.register(cap_b).unwrap();
        // A depends on B
        engine.add_dependency(&id_a, &id_b).unwrap();
        let order = engine.topological_order().unwrap();
        // B must appear before A
        let pos_a = order.iter().position(|id| id == &id_a).unwrap();
        let pos_b = order.iter().position(|id| id == &id_b).unwrap();
        assert!(pos_b < pos_a, "B should come before A in topological order");
    }

    #[test]
    fn test_composition_validation_ok() {
        let mut engine = CompositionEngine::new();
        let mut cap = make_cap("part_one");
        cap.contract
            .outputs
            .insert("result".to_owned(), "String".to_owned());
        let id = cap.id.clone();
        engine.register(cap).unwrap();

        let mut target = CapabilityContract::default();
        target
            .outputs
            .insert("result".to_owned(), "String".to_owned());

        engine.validate_composition(&[id], &target).unwrap();
    }

    #[test]
    fn test_composition_validation_missing_output() {
        let mut engine = CompositionEngine::new();
        let cap = make_cap("part_one"); // no outputs
        let id = cap.id.clone();
        engine.register(cap).unwrap();

        let mut target = CapabilityContract::default();
        target
            .outputs
            .insert("missing_output".to_owned(), "u64".to_owned());

        let err = engine.validate_composition(&[id], &target);
        assert!(matches!(
            err,
            Err(CompositionError::IncompatibleContracts { .. })
        ));
    }
}
