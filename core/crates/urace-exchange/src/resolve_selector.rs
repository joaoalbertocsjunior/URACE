//! Cheaper-of selector for freeform prompts (pr10 feature).
//!
//! Given a freeform prompt and a candidate-cost vector, pick the cheapest
//! admissible strategy out of `{UseFree, Borrow, EscrowRebuild, ExecutorDirect}`.
//! Called by the runtime loop and the MCP server before any executor dispatch
//! when `ResolveSelectorConfig::cheaper_of_enabled == true`.
//!
//! Admissibility rules:
//! - `UseFree` is admissible iff `inputs.free_available`.
//! - `Borrow` and `EscrowRebuild` are blocked when `caller_credit_ucr <
//!   credit_floor_ucr` (floor gate).
//! - `ExecutorDirect` is always admissible when the executor cost is provided.
//! - When the candidate set is empty, fall back per `NoCreditFallback`.
//!
//! Matching: the catalog is scanned by title substring (case-folded). The
//! first matching atom is surfaced as `matched_atom_id` iff a `Borrow`
//! candidate is attached.

use crate::feature_catalog::FeatureCatalog;
use urace_config::{NoCreditFallback, ResolveSelectorConfig};

/// Cost inputs for the freeform resolver.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FreeformCostInputs {
    /// Caller holds a free-tier grant valid for this prompt.
    pub free_available: bool,
    /// Caller's spendable UCR balance (base units).
    pub caller_credit_ucr: u64,
    /// Expected direct executor cost (base units).
    pub executor_cost_ucr: Option<u64>,
    /// Quoted escrow-rebuild cost (base units).
    pub escrow_cost_ucr: Option<u64>,
    /// Quoted borrow price for the matched atom (base units).
    pub borrow_price_ucr: Option<u64>,
}

/// Strategy picked by the selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolveStrategy {
    UseFree,
    Borrow,
    EscrowRebuild,
    ExecutorDirect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveDecision {
    pub strategy: ResolveStrategy,
    pub cost_ucr: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveOutcome {
    pub decision: ResolveDecision,
    pub matched_atom_id: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("resolver disabled (cheaper_of_enabled = false)")]
    Disabled,
    #[error("no feasible candidate and no_credit_fallback = NoFallback")]
    NoFeasibleCandidate,
}

fn match_prompt(catalog: &FeatureCatalog, prompt: &str) -> Option<String> {
    let needle = prompt.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    catalog
        .list_atoms()
        .into_iter()
        .find(|a| a.title.to_lowercase().contains(&needle))
        .map(|a| a.id)
}

/// Pick the cheapest admissible strategy.
pub fn resolve_freeform_prompt(
    cfg: &ResolveSelectorConfig,
    catalog: &FeatureCatalog,
    prompt: &str,
    inputs: &FreeformCostInputs,
) -> Result<ResolveOutcome, ResolveError> {
    if !cfg.cheaper_of_enabled {
        return Err(ResolveError::Disabled);
    }

    let below_floor = inputs.caller_credit_ucr < cfg.credit_floor_ucr;
    let matched = inputs
        .borrow_price_ucr
        .and_then(|_| match_prompt(catalog, prompt));

    let mut candidates: Vec<(ResolveStrategy, u64, Option<String>)> = Vec::with_capacity(4);
    if inputs.free_available {
        candidates.push((ResolveStrategy::UseFree, 0, None));
    }
    if !below_floor {
        if let Some(p) = inputs.borrow_price_ucr {
            candidates.push((ResolveStrategy::Borrow, p, matched.clone()));
        }
        if let Some(c) = inputs.escrow_cost_ucr {
            candidates.push((ResolveStrategy::EscrowRebuild, c, None));
        }
    }
    if let Some(c) = inputs.executor_cost_ucr {
        candidates.push((ResolveStrategy::ExecutorDirect, c, None));
    }

    if candidates.is_empty() {
        return match cfg.no_credit_fallback {
            NoCreditFallback::DegradeToFree => Ok(ResolveOutcome {
                decision: ResolveDecision {
                    strategy: ResolveStrategy::UseFree,
                    cost_ucr: 0,
                },
                matched_atom_id: None,
            }),
            NoCreditFallback::NoFallback => Err(ResolveError::NoFeasibleCandidate),
        };
    }

    candidates.sort_by_key(|c| c.1);
    let (strategy, cost, atom) = candidates.into_iter().next().expect("non-empty");
    Ok(ResolveOutcome {
        decision: ResolveDecision {
            strategy,
            cost_ucr: cost,
        },
        matched_atom_id: atom,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> ResolveSelectorConfig {
        ResolveSelectorConfig {
            cheaper_of_enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn disabled_returns_disabled() {
        let cfg = ResolveSelectorConfig::default();
        let cat = FeatureCatalog::new();
        let err = resolve_freeform_prompt(&cfg, &cat, "x", &FreeformCostInputs::default())
            .expect_err("must reject when disabled");
        assert_eq!(err, ResolveError::Disabled);
    }

    #[test]
    fn empty_candidate_set_no_fallback_errors() {
        let cfg = enabled();
        let cat = FeatureCatalog::new();
        let err = resolve_freeform_prompt(&cfg, &cat, "x", &FreeformCostInputs::default())
            .expect_err("empty set must error with NoFallback");
        assert_eq!(err, ResolveError::NoFeasibleCandidate);
    }

    #[test]
    fn empty_candidate_set_degrade_to_free_returns_free() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            no_credit_fallback: NoCreditFallback::DegradeToFree,
            ..Default::default()
        };
        let cat = FeatureCatalog::new();
        let out = resolve_freeform_prompt(&cfg, &cat, "x", &FreeformCostInputs::default())
            .expect("degrade must succeed");
        assert_eq!(out.decision.strategy, ResolveStrategy::UseFree);
        assert_eq!(out.decision.cost_ucr, 0);
    }

    #[test]
    fn picks_cheapest_across_three_candidates() {
        let cfg = enabled();
        let cat = FeatureCatalog::new();
        let inputs = FreeformCostInputs {
            caller_credit_ucr: 1_000_000,
            executor_cost_ucr: Some(1000),
            escrow_cost_ucr: Some(500),
            borrow_price_ucr: Some(250),
            ..Default::default()
        };
        let out = resolve_freeform_prompt(&cfg, &cat, "x", &inputs).expect("admissible");
        assert_eq!(out.decision.strategy, ResolveStrategy::Borrow);
        assert_eq!(out.decision.cost_ucr, 250);
    }

    #[test]
    fn below_floor_blocks_borrow_and_escrow() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 1_000_000,
            ..Default::default()
        };
        let cat = FeatureCatalog::new();
        let inputs = FreeformCostInputs {
            caller_credit_ucr: 500,
            executor_cost_ucr: Some(1000),
            escrow_cost_ucr: Some(500),
            borrow_price_ucr: Some(250),
            ..Default::default()
        };
        let out =
            resolve_freeform_prompt(&cfg, &cat, "x", &inputs).expect("exec-direct admissible");
        assert_eq!(out.decision.strategy, ResolveStrategy::ExecutorDirect);
        assert_eq!(out.decision.cost_ucr, 1000);
    }

    #[test]
    fn free_tier_beats_everything() {
        let cfg = enabled();
        let cat = FeatureCatalog::new();
        let inputs = FreeformCostInputs {
            free_available: true,
            caller_credit_ucr: 1_000_000,
            executor_cost_ucr: Some(1),
            escrow_cost_ucr: Some(1),
            borrow_price_ucr: Some(1),
        };
        let out = resolve_freeform_prompt(&cfg, &cat, "x", &inputs).expect("admissible");
        assert_eq!(out.decision.strategy, ResolveStrategy::UseFree);
        assert_eq!(out.decision.cost_ucr, 0);
    }
}
