//! Composition engine: builds and queries a petgraph DAG of capabilities.

use crate::capability::{Capability, Composition, DependencyKind, SemanticDescriptor};
use petgraph::algo::toposort;
use petgraph::graph::DiGraph;
use std::collections::HashMap;
use urace_types::SourceProvenance;

/// Directed graph where nodes are capability IDs and edges carry dependency kind.
pub type CapabilityGraph = DiGraph<String, DependencyKind>;

pub struct CompositionEngine {
    capabilities: HashMap<String, Capability>,
    pub graph: CapabilityGraph,
    node_indices: HashMap<String, petgraph::graph::NodeIndex>,
}

impl CompositionEngine {
    pub fn new() -> Self {
        Self {
            capabilities: HashMap::new(),
            graph: DiGraph::new(),
            node_indices: HashMap::new(),
        }
    }

    /// Register a capability and add a node to the graph.
    pub fn register(&mut self, cap: Capability) {
        let idx = self.graph.add_node(cap.id.clone());
        self.node_indices.insert(cap.id.clone(), idx);
        self.capabilities.insert(cap.id.clone(), cap);
    }

    /// Add a directed dependency edge: `from_id` depends on `to_id`.
    pub fn add_dependency(
        &mut self,
        from_id: &str,
        to_id: &str,
        kind: DependencyKind,
    ) -> Result<(), CompositionError> {
        let from = *self
            .node_indices
            .get(from_id)
            .ok_or_else(|| CompositionError::UnknownCapability(from_id.to_owned()))?;
        let to = *self
            .node_indices
            .get(to_id)
            .ok_or_else(|| CompositionError::UnknownCapability(to_id.to_owned()))?;
        self.graph.add_edge(from, to, kind);
        Ok(())
    }

    /// Returns true when the graph contains no cycles (is a valid DAG).
    pub fn is_acyclic(&self) -> bool {
        toposort(&self.graph, None).is_ok()
    }

    /// Compose capability `a` → capability `b`, checking contract compatibility.
    ///
    /// At least one output type of `a` must match an input type of `b`.
    pub fn compose(
        &self,
        a_id: &str,
        b_id: &str,
        name: &str,
    ) -> Result<Composition, CompositionError> {
        let a = self
            .capabilities
            .get(a_id)
            .ok_or_else(|| CompositionError::UnknownCapability(a_id.to_owned()))?;
        let b = self
            .capabilities
            .get(b_id)
            .ok_or_else(|| CompositionError::UnknownCapability(b_id.to_owned()))?;

        let compatible = a.contract.outputs.iter().any(|out| {
            b.contract
                .inputs
                .iter()
                .any(|inp| inp.type_name == out.type_name)
        });

        let mut errors = vec![];
        if !compatible {
            errors.push(format!(
                "No compatible output→input type between '{}' and '{}'",
                a.name, b.name
            ));
        }

        let mut merged_tags = a.semantic_descriptor.tags.clone();
        merged_tags.extend(b.semantic_descriptor.tags.clone());
        merged_tags.dedup();

        let derived_provenance =
            SourceProvenance::taint_all([a.source_provenance, b.source_provenance]);

        Ok(Composition {
            id: uuid::Uuid::now_v7().to_string(),
            name: name.to_owned(),
            component_ids: vec![a_id.to_owned(), b_id.to_owned()],
            semantic_descriptor: SemanticDescriptor {
                domain: a.semantic_descriptor.domain.clone(),
                function: format!(
                    "{}->{}",
                    a.semantic_descriptor.function, b.semantic_descriptor.function
                ),
                input_types: a
                    .contract
                    .inputs
                    .iter()
                    .map(|p| p.type_name.clone())
                    .collect(),
                output_types: b
                    .contract
                    .outputs
                    .iter()
                    .map(|p| p.type_name.clone())
                    .collect(),
                constraints: Default::default(),
                tags: merged_tags,
            },
            is_valid: errors.is_empty(),
            validation_errors: errors,
            source_provenance: derived_provenance,
        })
    }

    /// Topological ordering of all registered capability IDs (roots first).
    pub fn topological_order(&self) -> Result<Vec<String>, CompositionError> {
        toposort(&self.graph, None)
            .map(|indices| indices.iter().map(|i| self.graph[*i].clone()).collect())
            .map_err(|_| CompositionError::CycleDetected)
    }

    /// Find the first capability whose semantic fingerprint matches the given value.
    pub fn find_by_fingerprint(&self, fingerprint: &str) -> Option<&Capability> {
        self.capabilities
            .values()
            .find(|c| c.semantic_fingerprint() == fingerprint)
    }
}

impl Default for CompositionEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CompositionError {
    #[error("unknown capability: {0}")]
    UnknownCapability(String),
    #[error("cycle detected in capability graph")]
    CycleDetected,
    #[error("incompatible contracts: {0}")]
    IncompatibleContracts(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capability, ContractParam};

    fn cap_with_io(name: &str, inputs: &[&str], outputs: &[&str]) -> Capability {
        let mut cap = Capability::new(name, "1.0.0", name);
        cap.semantic_descriptor.function = name.to_owned();
        for t in inputs {
            cap.contract.inputs.push(ContractParam {
                name: t.to_string(),
                type_name: t.to_string(),
                required: true,
            });
        }
        for t in outputs {
            cap.contract.outputs.push(ContractParam {
                name: t.to_string(),
                type_name: t.to_string(),
                required: true,
            });
        }
        cap
    }

    #[test]
    fn test_register_and_find_by_fingerprint() {
        let mut engine = CompositionEngine::new();
        let mut cap = Capability::new("tokenize", "1.0.0", "desc");
        cap.semantic_descriptor.function = "tokenize".to_owned();
        let fp = cap.semantic_fingerprint();
        engine.register(cap);
        assert!(engine.find_by_fingerprint(&fp).is_some());
    }

    #[test]
    fn test_add_dependency_unknown_cap_errors() {
        let mut engine = CompositionEngine::new();
        let result = engine.add_dependency("ghost", "phantom", DependencyKind::RequiredInput);
        assert!(matches!(
            result,
            Err(CompositionError::UnknownCapability(_))
        ));
    }

    #[test]
    fn test_acyclic_simple_graph() {
        let mut engine = CompositionEngine::new();
        let a = Capability::new("A", "1.0.0", "");
        let b = Capability::new("B", "1.0.0", "");
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        engine
            .add_dependency(&a_id, &b_id, DependencyKind::RequiredInput)
            .unwrap();
        assert!(engine.is_acyclic());
    }

    #[test]
    fn test_cycle_detected() {
        let mut engine = CompositionEngine::new();
        let a = Capability::new("A", "1.0.0", "");
        let b = Capability::new("B", "1.0.0", "");
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        engine
            .add_dependency(&a_id, &b_id, DependencyKind::RequiredInput)
            .unwrap();
        engine
            .add_dependency(&b_id, &a_id, DependencyKind::RequiredInput)
            .unwrap();
        assert!(!engine.is_acyclic());
    }

    #[test]
    fn test_compose_compatible_contracts() {
        let mut engine = CompositionEngine::new();
        let a = cap_with_io("A", &["string"], &["token"]);
        let b = cap_with_io("B", &["token"], &["label"]);
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        let comp = engine.compose(&a_id, &b_id, "A->B").unwrap();
        assert!(comp.is_valid);
        assert!(comp.validation_errors.is_empty());
    }

    #[test]
    fn test_compose_incompatible_contracts_is_invalid() {
        let mut engine = CompositionEngine::new();
        let a = cap_with_io("A", &["string"], &["token"]);
        let b = cap_with_io("B", &["image"], &["label"]);
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        let comp = engine.compose(&a_id, &b_id, "A->B").unwrap();
        assert!(!comp.is_valid);
        assert!(!comp.validation_errors.is_empty());
    }

    #[test]
    fn test_compose_source_provenance_taint_max() {
        use urace_types::SourceProvenance;
        let mut engine = CompositionEngine::new();
        let mut a = cap_with_io("A", &["string"], &["token"]);
        a.source_provenance = SourceProvenance::MintedFree;
        let mut b = cap_with_io("B", &["token"], &["label"]);
        b.source_provenance = SourceProvenance::BorrowedRequired;
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        let comp = engine.compose(&a_id, &b_id, "A->B").unwrap();
        assert_eq!(comp.source_provenance, SourceProvenance::BorrowedRequired);
    }

    #[test]
    fn test_topological_order() {
        let mut engine = CompositionEngine::new();
        let a = Capability::new("A", "1.0.0", "");
        let b = Capability::new("B", "1.0.0", "");
        let a_id = a.id.clone();
        let b_id = b.id.clone();
        engine.register(a);
        engine.register(b);
        engine
            .add_dependency(&a_id, &b_id, DependencyKind::RequiredInput)
            .unwrap();
        let order = engine.topological_order().unwrap();
        assert_eq!(order.len(), 2);
        // A must come before B in topological order
        let a_pos = order.iter().position(|x| x == &a_id).unwrap();
        let b_pos = order.iter().position(|x| x == &b_id).unwrap();
        assert!(a_pos < b_pos);
    }
}
