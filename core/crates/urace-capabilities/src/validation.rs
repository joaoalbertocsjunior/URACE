//! Composition validation: ensures all component capabilities are in an accepted state.

use crate::capability::{Capability, CapabilityState, Composition};

pub struct CompositionValidator;

impl CompositionValidator {
    /// Validate a composition: every component must be `Accepted` or `Published`.
    ///
    /// Also propagates any contract-level errors already recorded on the composition.
    pub fn validate(composition: &Composition, all_caps: &[&Capability]) -> ValidationResult {
        let mut errors = vec![];

        for cid in &composition.component_ids {
            match all_caps.iter().find(|c| c.id == *cid) {
                None => errors.push(format!("component '{}' not found", cid)),
                Some(c) => match c.state {
                    CapabilityState::Accepted | CapabilityState::Published => {}
                    _ => errors.push(format!(
                        "component '{}' not in accepted state ({:?})",
                        c.name, c.state
                    )),
                },
            }
        }

        if !composition.is_valid {
            errors.extend(composition.validation_errors.clone());
        }

        ValidationResult {
            is_valid: errors.is_empty(),
            errors,
        }
    }
}

pub struct ValidationResult {
    pub is_valid: bool,
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Capability, CapabilityState, Composition, SemanticDescriptor};

    fn accepted_cap(name: &str) -> Capability {
        let mut cap = Capability::new(name, "1.0.0", name);
        cap.state = CapabilityState::Accepted;
        cap
    }

    fn proposed_cap(name: &str) -> Capability {
        Capability::new(name, "1.0.0", name)
    }

    fn composition_for(ids: Vec<String>) -> Composition {
        Composition {
            id: uuid::Uuid::now_v7().to_string(),
            name: "test".to_owned(),
            component_ids: ids,
            semantic_descriptor: SemanticDescriptor::default(),
            is_valid: true,
            validation_errors: vec![],
            source_provenance: Default::default(),
        }
    }

    #[test]
    fn test_validate_accepted_components_ok() {
        let a = accepted_cap("A");
        let b = accepted_cap("B");
        let comp = composition_for(vec![a.id.clone(), b.id.clone()]);
        let result = CompositionValidator::validate(&comp, &[&a, &b]);
        assert!(result.is_valid);
        assert!(result.errors.is_empty());
    }

    #[test]
    fn test_validate_proposed_component_fails() {
        let a = accepted_cap("A");
        let b = proposed_cap("B"); // still Proposed
        let comp = composition_for(vec![a.id.clone(), b.id.clone()]);
        let result = CompositionValidator::validate(&comp, &[&a, &b]);
        assert!(!result.is_valid);
        assert!(result.errors.iter().any(|e| e.contains("B")));
    }

    #[test]
    fn test_validate_missing_component_fails() {
        let a = accepted_cap("A");
        let comp = composition_for(vec![a.id.clone(), "ghost-id".to_owned()]);
        let result = CompositionValidator::validate(&comp, &[&a]);
        assert!(!result.is_valid);
        assert!(result.errors.iter().any(|e| e.contains("ghost-id")));
    }
}
