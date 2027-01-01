//! E3: Default freeform-prompt feature-resolve path.
//!
//! One entry point — [`resolve_freeform_prompt`] — that both the CLI
//! `propose` command and the MCP `execute_task` handler route through
//! before dispatching any executor. The function is pure policy: it
//! looks the prompt up against the current `FeatureCatalog`, builds a
//! single [`ResolveQuery`] from caller-supplied cost inputs, and hands
//! the decision back to the caller.
//!
//! Determinism invariant: identical (prompt, catalog state, cost inputs)
//! always produce an identical [`FreeformResolution`]. The snapshot
//! test suite below pins that invariant per route.

use crate::feature_catalog::FeatureCatalog;
use crate::feature_matcher::{best_match, MatchScore};
use crate::resolve_selector::{resolve, ResolveDecision, ResolveError, ResolveQuery};
use urace_config::ResolveSelectorConfig;

/// Cost estimates gathered by the caller for the single matched feature.
/// Any field left `None` removes that candidate from arbitration.
#[derive(Debug, Clone, Default)]
pub struct FreeformCostInputs {
    pub free_available: bool,
    pub caller_credit_ucr: u64,
    pub executor_cost_ucr: Option<u64>,
    pub escrow_cost_ucr: Option<u64>,
    pub borrow_price_ucr: Option<u64>,
}

/// Outcome of [`resolve_freeform_prompt`].
#[derive(Debug, Clone, PartialEq)]
pub struct FreeformResolution {
    /// The catalog match used to drive the resolve, if any.
    pub matched_atom_id: Option<String>,
    /// The resolve-selector decision for the matched atom.
    pub decision: ResolveDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FreeformResolveError {
    #[error("empty prompt")]
    EmptyPrompt,
    #[error("resolve failed: {0}")]
    Resolve(#[from] ResolveError),
}

/// Route a freeform prompt through the cheaper-of selector.
///
/// Behaviour:
/// - Empty prompt → error (caller must gate upstream).
/// - Catalog miss → the prompt is used as the synthetic fragment id so
///   the arbitration still runs on caller-supplied costs; snapshot
///   stays deterministic because the prompt is stable.
/// - Catalog hit → the matched atom id becomes the fragment id and is
///   echoed back in `FreeformResolution`.
///
/// No bypass path: callers never dispatch to an executor without first
/// inspecting the returned decision.
pub fn resolve_freeform_prompt(
    cfg: &ResolveSelectorConfig,
    catalog: &FeatureCatalog,
    prompt: &str,
    inputs: &FreeformCostInputs,
) -> Result<FreeformResolution, FreeformResolveError> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err(FreeformResolveError::EmptyPrompt);
    }

    let matched: Option<MatchScore> = best_match(trimmed, catalog);
    let fragment_id = matched
        .as_ref()
        .map(|m| m.atom_id.clone())
        .unwrap_or_else(|| format!("freeform:{}", &trimmed[..trimmed.len().min(96)]));

    let query = ResolveQuery {
        fragment_id,
        free_available: inputs.free_available,
        caller_credit_ucr: inputs.caller_credit_ucr,
        executor_cost_ucr: inputs.executor_cost_ucr,
        escrow_cost_ucr: inputs.escrow_cost_ucr,
        borrow_price_ucr: inputs.borrow_price_ucr,
    };

    let decision = resolve(cfg, &query)?;
    Ok(FreeformResolution {
        matched_atom_id: matched.map(|m| m.atom_id),
        decision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genesis_catalog::seed_genesis_catalog;
    use crate::resolve_selector::ResolveStrategy;
    use urace_types::SourceProvenance;

    fn cfg() -> ResolveSelectorConfig {
        ResolveSelectorConfig {
            cheaper_of_enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn empty_prompt_rejected() {
        let cat = FeatureCatalog::new();
        let err = resolve_freeform_prompt(&cfg(), &cat, "   ", &FreeformCostInputs::default())
            .unwrap_err();
        assert_eq!(err, FreeformResolveError::EmptyPrompt);
    }

    #[test]
    fn miss_uses_prompt_as_fragment_id() {
        let cat = FeatureCatalog::new();
        let out = resolve_freeform_prompt(
            &cfg(),
            &cat,
            "do a brand new thing",
            &FreeformCostInputs {
                executor_cost_ucr: Some(10),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(out.matched_atom_id, None);
        assert!(out.decision.fragment_id.starts_with("freeform:"));
        assert_eq!(out.decision.strategy, ResolveStrategy::ExecutorDirect);
    }

    #[test]
    fn hit_uses_matched_atom_id_as_fragment_id() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        let out = resolve_freeform_prompt(
            &cfg(),
            &cat,
            "governance authority policy enforcement",
            &FreeformCostInputs {
                free_available: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(out.matched_atom_id.is_some());
        assert_eq!(out.decision.strategy, ResolveStrategy::UseFree);
        assert_eq!(
            out.decision.derived_provenance,
            SourceProvenance::MintedFree
        );
    }

    #[test]
    fn identical_prompt_resolves_identically_under_equal_inputs() {
        let cat = FeatureCatalog::new();
        seed_genesis_catalog(&cat).unwrap();
        let inputs = FreeformCostInputs {
            executor_cost_ucr: Some(50),
            escrow_cost_ucr: Some(30),
            borrow_price_ucr: Some(80),
            caller_credit_ucr: 1_000,
            ..Default::default()
        };
        let a = resolve_freeform_prompt(&cfg(), &cat, "kademlia dht gossip", &inputs).unwrap();
        let b = resolve_freeform_prompt(&cfg(), &cat, "kademlia dht gossip", &inputs).unwrap();
        assert_eq!(a, b, "deterministic resolve snapshot");
    }

    #[test]
    fn disabled_selector_is_the_bypass_block() {
        // No bypass path: when the selector is disabled the function errors
        // rather than silently falling through to the executor.
        let cat = FeatureCatalog::new();
        let err = resolve_freeform_prompt(
            &ResolveSelectorConfig::default(),
            &cat,
            "anything at all",
            &FreeformCostInputs {
                executor_cost_ucr: Some(1),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            FreeformResolveError::Resolve(ResolveError::Disabled)
        ));
    }
}
