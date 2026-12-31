//! Phase 0d.16 — Capability-filtered context assembler.
//!
//! The parse step feeds a quorum of models with examples, schemas, and verb
//! documentation. Without filtering, every caller sees every example — a
//! leak of settlement internals to a non-settlement caller, or of upgrade
//! examples to a non-upgrade caller. This assembler intersects the caller's
//! [`DelegationSet`] with the context registry so each parse only sees
//! fragments the caller is authorized to use.
//!
//! The registry is a static table keyed by `id`; each fragment declares the
//! capabilities a caller must hold. Iteration order is the registry's input
//! order (deterministic). A byte budget caps the total size; fragments past
//! the budget are skipped, never truncated.

use crate::composition_guard::{CapabilitySet, DelegationSet};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq)]
pub struct ContextFragment {
    pub id: String,
    pub required_capabilities: Vec<String>,
    pub body: String,
}

impl ContextFragment {
    pub fn new<S: Into<String>>(
        id: S,
        required: impl IntoIterator<Item = S>,
        body: S,
    ) -> Self {
        Self {
            id: id.into(),
            required_capabilities: required.into_iter().map(Into::into).collect(),
            body: body.into(),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum ContextError {
    #[error("registry is empty — refusing to assemble with no fragments")]
    EmptyRegistry,
    #[error("duplicate fragment id '{0}' in registry")]
    DuplicateFragmentId(String),
    #[error("byte budget must be non-zero")]
    ZeroByteBudget,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssembledContext {
    pub included_ids: Vec<String>,
    pub excluded_by_capability: Vec<String>,
    pub excluded_by_budget: Vec<String>,
    pub body: String,
    pub bytes_used: usize,
}

#[derive(Debug)]
pub struct ContextAssembler {
    registry: Vec<ContextFragment>,
    byte_budget: usize,
}

impl ContextAssembler {
    pub fn new(
        registry: Vec<ContextFragment>,
        byte_budget: usize,
    ) -> Result<Self, ContextError> {
        if registry.is_empty() {
            return Err(ContextError::EmptyRegistry);
        }
        if byte_budget == 0 {
            return Err(ContextError::ZeroByteBudget);
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for f in &registry {
            if !seen.insert(f.id.clone()) {
                return Err(ContextError::DuplicateFragmentId(f.id.clone()));
            }
        }
        Ok(Self {
            registry,
            byte_budget,
        })
    }

    pub fn fragment_count(&self) -> usize {
        self.registry.len()
    }

    pub fn byte_budget(&self) -> usize {
        self.byte_budget
    }

    pub fn assemble(&self, delegation: &DelegationSet) -> AssembledContext {
        let mut body = String::new();
        let mut included_ids = Vec::new();
        let mut excluded_by_capability = Vec::new();
        let mut excluded_by_budget = Vec::new();
        let mut bytes_used = 0usize;

        for f in &self.registry {
            if !caller_has_all(&delegation.granted, &f.required_capabilities) {
                excluded_by_capability.push(f.id.clone());
                continue;
            }
            let add = f.body.len() + if body.is_empty() { 0 } else { 1 };
            if bytes_used.saturating_add(add) > self.byte_budget {
                excluded_by_budget.push(f.id.clone());
                continue;
            }
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(&f.body);
            bytes_used = bytes_used.saturating_add(add);
            included_ids.push(f.id.clone());
        }

        AssembledContext {
            included_ids,
            excluded_by_capability,
            excluded_by_budget,
            body,
            bytes_used,
        }
    }
}

fn caller_has_all(granted: &CapabilitySet, required: &[String]) -> bool {
    required.iter().all(|c| granted.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Vec<ContextFragment> {
        vec![
            ContextFragment {
                id: "ledger-mint-doc".into(),
                required_capabilities: vec!["urace-ledger::op".into(), "write.irreversible".into()],
                body: "mint example body (10 bytes extra padding)".into(),
            },
            ContextFragment {
                id: "authority-resolve-doc".into(),
                required_capabilities: vec!["urace-authority::op".into(), "read".into()],
                body: "resolve example".into(),
            },
            ContextFragment {
                id: "settlement-doc".into(),
                required_capabilities: vec!["urace-settlement::op".into()],
                body: "settlement internals".into(),
            },
        ]
    }

    #[test]
    fn empty_registry_rejected() {
        let err = ContextAssembler::new(vec![], 1024).unwrap_err();
        assert_eq!(err, ContextError::EmptyRegistry);
    }

    #[test]
    fn zero_budget_rejected() {
        let err = ContextAssembler::new(registry(), 0).unwrap_err();
        assert_eq!(err, ContextError::ZeroByteBudget);
    }

    #[test]
    fn duplicate_fragment_id_rejected() {
        let mut r = registry();
        r.push(r[0].clone());
        let err = ContextAssembler::new(r, 1024).unwrap_err();
        assert_eq!(
            err,
            ContextError::DuplicateFragmentId("ledger-mint-doc".into())
        );
    }

    #[test]
    fn caller_sees_only_authorized_fragments() {
        let asm = ContextAssembler::new(registry(), 1024).expect("ok");
        let delegation =
            DelegationSet::from_strings(["urace-authority::op", "read"]);
        let out = asm.assemble(&delegation);
        assert_eq!(out.included_ids, vec!["authority-resolve-doc".to_string()]);
        assert!(out
            .excluded_by_capability
            .contains(&"ledger-mint-doc".to_string()));
        assert!(out
            .excluded_by_capability
            .contains(&"settlement-doc".to_string()));
    }

    #[test]
    fn empty_delegation_excludes_everything() {
        let asm = ContextAssembler::new(registry(), 1024).expect("ok");
        let out = asm.assemble(&DelegationSet::default());
        assert!(out.included_ids.is_empty());
        assert_eq!(out.excluded_by_capability.len(), 3);
        assert!(out.body.is_empty());
    }

    #[test]
    fn full_delegation_includes_all_when_budget_sufficient() {
        let asm = ContextAssembler::new(registry(), 10_000).expect("ok");
        let delegation = DelegationSet::from_strings([
            "urace-ledger::op",
            "write.irreversible",
            "urace-authority::op",
            "read",
            "urace-settlement::op",
        ]);
        let out = asm.assemble(&delegation);
        assert_eq!(out.included_ids.len(), 3);
        assert!(out.excluded_by_budget.is_empty());
    }

    #[test]
    fn byte_budget_skips_overflowing_fragments() {
        // Budget sized so only the first two authorized fragments fit.
        let asm = ContextAssembler::new(registry(), 60).expect("ok");
        let delegation = DelegationSet::from_strings([
            "urace-ledger::op",
            "write.irreversible",
            "urace-authority::op",
            "read",
            "urace-settlement::op",
        ]);
        let out = asm.assemble(&delegation);
        assert!(out.bytes_used <= 60);
        assert!(!out.included_ids.is_empty());
        assert!(!out.excluded_by_budget.is_empty());
    }

    #[test]
    fn assembly_is_deterministic_across_runs() {
        let asm = ContextAssembler::new(registry(), 1024).expect("ok");
        let delegation = DelegationSet::from_strings(["urace-authority::op", "read"]);
        let a = asm.assemble(&delegation);
        let b = asm.assemble(&delegation);
        assert_eq!(a, b);
    }
}
