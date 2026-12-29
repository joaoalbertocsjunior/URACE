//! Decomposition engine: breaks a capability into minimal semantic fragments.

use std::collections::HashMap;
use urace_types::EconomyScope;

use crate::capability::{Capability, Fragment, SemanticDescriptor};

pub struct DecompositionEngine;

impl DecompositionEngine {
    /// Decompose a capability into minimal fragments.
    ///
    /// If the capability's function string contains "->" it is a pipeline and is
    /// split at each arrow; otherwise it is already minimal (single fragment).
    ///
    /// Every produced fragment inherits the parent capability's [`EconomyScope`]
    /// — downstream composition (`compose_scope`) may re-taint to `max()`.
    pub fn decompose(cap: &Capability) -> Vec<Fragment> {
        let functions: Vec<&str> = cap.semantic_descriptor.function.split("->").collect();
        if functions.len() <= 1 {
            let mut f = Fragment::new(&cap.id, &cap.name);
            f.semantic_descriptor = cap.semantic_descriptor.clone();
            f.contract = cap.contract.clone();
            f.is_minimal = true;
            f.economy_scope = cap.economy_scope;
            return vec![f];
        }

        let total = functions.len();
        functions
            .iter()
            .enumerate()
            .map(|(i, func)| {
                let mut f = Fragment::new(&cap.id, &format!("{}-step-{}", cap.name, i));
                f.semantic_descriptor = SemanticDescriptor {
                    domain: cap.semantic_descriptor.domain.clone(),
                    function: func.trim().to_owned(),
                    input_types: if i == 0 {
                        cap.contract
                            .inputs
                            .iter()
                            .map(|p| p.type_name.clone())
                            .collect()
                    } else {
                        vec![]
                    },
                    output_types: if i == total - 1 {
                        cap.contract
                            .outputs
                            .iter()
                            .map(|p| p.type_name.clone())
                            .collect()
                    } else {
                        vec![]
                    },
                    constraints: Default::default(),
                    tags: cap.semantic_descriptor.tags.clone(),
                };
                f.is_minimal = true;
                f.economy_scope = cap.economy_scope;
                f
            })
            .collect()
    }

    /// B1: group a set of fragments by their [`EconomyScope`].
    ///
    /// Composition candidates are picked within a group; cross-group picks
    /// produce a composite tainted to `EconomyScope::Required` via the max-rule
    /// enforced in `urace-exchange::composition` (A4).
    pub fn group_by_scope(fragments: &[Fragment]) -> HashMap<EconomyScope, Vec<&Fragment>> {
        let mut buckets: HashMap<EconomyScope, Vec<&Fragment>> = HashMap::new();
        for f in fragments {
            buckets.entry(f.economy_scope).or_default().push(f);
        }
        buckets
    }

    /// B1: compute the `max()` scope taint of a composition candidate set.
    ///
    /// Pure helper — the authoritative composition path still lives in
    /// `urace-exchange::composition` (A4). This is for *decomposition-side*
    /// grouping so callers can preview the taint before composing.
    pub fn compose_scope<'a, I: IntoIterator<Item = &'a Fragment>>(frags: I) -> EconomyScope {
        frags
            .into_iter()
            .fold(EconomyScope::MetaOnly, |acc, f| acc.max(f.economy_scope))
    }

    /// A fragment is minimal when its function name does not contain "->".
    pub fn is_minimal(fragment: &Fragment) -> bool {
        !fragment.semantic_descriptor.function.contains("->")
    }

    /// Assess whether a set of fragments is properly minimal.
    pub fn assess_minimality(fragments: &[Fragment]) -> MinimalityAssessment {
        let total = fragments.len();
        let minimal_count = fragments.iter().filter(|f| f.is_minimal).count();
        MinimalityAssessment {
            total_fragments: total,
            minimal_count,
            over_decomposed: minimal_count == 0 && total > 1,
        }
    }
}

pub struct MinimalityAssessment {
    pub total_fragments: usize,
    pub minimal_count: usize,
    pub over_decomposed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capability, ContractParam};

    fn simple_cap(function: &str) -> Capability {
        let mut cap = Capability::new("cap", "1.0.0", "");
        cap.semantic_descriptor.function = function.to_owned();
        cap.contract.inputs.push(ContractParam {
            name: "in".to_owned(),
            type_name: "string".to_owned(),
            required: true,
        });
        cap.contract.outputs.push(ContractParam {
            name: "out".to_owned(),
            type_name: "token".to_owned(),
            required: true,
        });
        cap
    }

    #[test]
    fn test_decompose_minimal_capability() {
        let cap = simple_cap("tokenize");
        let frags = DecompositionEngine::decompose(&cap);
        assert_eq!(frags.len(), 1);
        assert!(frags[0].is_minimal);
        assert_eq!(frags[0].semantic_descriptor.function, "tokenize");
    }

    #[test]
    fn test_decompose_composed_capability() {
        let cap = simple_cap("tokenize->classify");
        let frags = DecompositionEngine::decompose(&cap);
        assert_eq!(frags.len(), 2);
        assert!(frags[0].is_minimal);
        assert!(frags[1].is_minimal);
        assert_eq!(frags[0].semantic_descriptor.function, "tokenize");
        assert_eq!(frags[1].semantic_descriptor.function, "classify");
        // First fragment inherits inputs, last inherits outputs
        assert!(!frags[0].semantic_descriptor.input_types.is_empty());
        assert!(!frags[1].semantic_descriptor.output_types.is_empty());
    }

    // ── B1 scope-aware decomposition ─────────────────────────────────────────
    #[test]
    fn b1_decomposed_fragments_inherit_parent_scope() {
        let mut cap = simple_cap("tokenize->classify");
        cap.economy_scope = EconomyScope::Required;
        let frags = DecompositionEngine::decompose(&cap);
        assert_eq!(frags.len(), 2);
        assert!(frags
            .iter()
            .all(|f| f.economy_scope == EconomyScope::Required));
    }

    #[test]
    fn b1_minimal_decomposition_preserves_scope() {
        let mut cap = simple_cap("tokenize");
        cap.economy_scope = EconomyScope::MetaOnly;
        let frags = DecompositionEngine::decompose(&cap);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0].economy_scope, EconomyScope::MetaOnly);
    }

    #[test]
    fn b1_group_by_scope_partitions_candidates() {
        let mut a = Fragment::new("c1", "a");
        a.economy_scope = EconomyScope::MetaOnly;
        let mut b = Fragment::new("c1", "b");
        b.economy_scope = EconomyScope::MetaOnly;
        let mut c = Fragment::new("c1", "c");
        c.economy_scope = EconomyScope::Required;
        let all = vec![a, b, c];
        let grouped = DecompositionEngine::group_by_scope(&all);
        assert_eq!(grouped.get(&EconomyScope::MetaOnly).unwrap().len(), 2);
        assert_eq!(grouped.get(&EconomyScope::Required).unwrap().len(), 1);
    }

    #[test]
    fn b1_compose_scope_max_rule_promotes_to_required() {
        let mut a = Fragment::new("c1", "a");
        a.economy_scope = EconomyScope::MetaOnly;
        let mut b = Fragment::new("c1", "b");
        b.economy_scope = EconomyScope::Required;
        assert_eq!(
            DecompositionEngine::compose_scope([&a, &b]),
            EconomyScope::Required
        );
    }

    #[test]
    fn b1_compose_scope_all_metaonly_stays_metaonly() {
        let mut a = Fragment::new("c1", "a");
        a.economy_scope = EconomyScope::MetaOnly;
        let mut b = Fragment::new("c1", "b");
        b.economy_scope = EconomyScope::MetaOnly;
        assert_eq!(
            DecompositionEngine::compose_scope([&a, &b]),
            EconomyScope::MetaOnly
        );
    }

    #[test]
    fn test_minimality_assessment() {
        let cap = simple_cap("tokenize->classify->embed");
        let frags = DecompositionEngine::decompose(&cap);
        let assessment = DecompositionEngine::assess_minimality(&frags);
        assert_eq!(assessment.total_fragments, 3);
        assert_eq!(assessment.minimal_count, 3);
        assert!(!assessment.over_decomposed);
    }
}
