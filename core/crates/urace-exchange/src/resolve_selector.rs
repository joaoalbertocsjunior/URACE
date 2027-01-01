//! ResolveSelector cheaper-of engine (E2).
//!
//! For each (feature, fragment) request, the selector:
//!
//! 1. Returns `UseFree` if a `(hash, MetaOnly)` impl exists locally — free is
//!    absolute, independent of price. Zero cost, `MintedFree` provenance.
//! 2. Otherwise prices three candidates and picks the minimum:
//!    - `ExecutorDirect` — rebuild locally (own executor budget).
//!    - `EscrowRebuild` — rebuild via the work market.
//!    - `BorrowRequired` — borrow directly from the Required rail.
//! 3. Drops `BorrowRequired` when the caller's credit balance is below
//!    `credit_floor_ucr` or when the config's policy forbids borrow.
//! 4. Drops `EscrowRebuild` when `escrow_quote_available` is false
//!    (e.g. quote-fetch timed out past `escrow_quote_timeout_ms`).
//!
//! Pluggable: callers pass a `ResolveQuery` per fragment with pre-priced
//! inputs. The estimator-side logic (how a given adapter prices a rebuild)
//! lives at the call site; this module is the arbitration policy.
//!
//! Composition-aware: use [`resolve_batch`] for a vector of fragment
//! queries; each fragment resolves independently.

use serde::{Deserialize, Serialize};
use urace_config::{NoCreditFallback, ResolveSelectorConfig};
use urace_types::SourceProvenance;

/// Which route the selector chose for a given fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolveStrategy {
    /// Local MetaOnly asset already present — zero cost, no new work.
    UseFree,
    /// Rebuild via the operator's own executor.
    ExecutorDirect,
    /// Rebuild via an escrowed work-market job.
    EscrowRebuild,
    /// Borrow directly from the Required rail.
    BorrowRequired,
}

impl ResolveStrategy {
    /// Provenance of the artifact produced by this strategy.
    #[must_use]
    pub const fn derived_provenance(self) -> SourceProvenance {
        match self {
            Self::UseFree => SourceProvenance::MintedFree,
            Self::ExecutorDirect => SourceProvenance::RebuiltExecutor,
            Self::EscrowRebuild => SourceProvenance::RebuiltEscrow,
            Self::BorrowRequired => SourceProvenance::BorrowedRequired,
        }
    }
}

/// Inputs for one fragment resolution.
#[derive(Debug, Clone)]
pub struct ResolveQuery {
    /// Stable fragment identifier (for reporting / dedup).
    pub fragment_id: String,
    /// True when a local `(hash, MetaOnly)` implementation satisfies the request.
    pub free_available: bool,
    /// Caller's current UCR balance in base units; used against `credit_floor_ucr`.
    pub caller_credit_ucr: u64,
    /// Executor rebuild quote in base units; `None` when the executor cannot rebuild.
    pub executor_cost_ucr: Option<u64>,
    /// Escrow rebuild quote in base units; `None` when no live quote is available
    /// (including the timed-out case).
    pub escrow_cost_ucr: Option<u64>,
    /// Borrow price in base units; `None` when the Required rail has no listing.
    pub borrow_price_ucr: Option<u64>,
}

/// Selector decision for one fragment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveDecision {
    pub fragment_id: String,
    pub strategy: ResolveStrategy,
    pub cost_ucr: u64,
    pub derived_provenance: SourceProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("selector disabled: no cheaper-of arbitration")]
    Disabled,
    #[error("no feasible strategy for fragment {0}")]
    NoFeasibleStrategy(String),
}

/// Resolve one fragment to its cheapest viable strategy.
pub fn resolve(
    cfg: &ResolveSelectorConfig,
    query: &ResolveQuery,
) -> Result<ResolveDecision, ResolveError> {
    if !cfg.cheaper_of_enabled {
        return Err(ResolveError::Disabled);
    }

    if query.free_available {
        return Ok(ResolveDecision {
            fragment_id: query.fragment_id.clone(),
            strategy: ResolveStrategy::UseFree,
            cost_ucr: 0,
            derived_provenance: ResolveStrategy::UseFree.derived_provenance(),
        });
    }

    let mut candidates: Vec<(ResolveStrategy, u64)> = Vec::with_capacity(3);
    if let Some(c) = query.executor_cost_ucr {
        candidates.push((ResolveStrategy::ExecutorDirect, c));
    }
    if let Some(c) = query.escrow_cost_ucr {
        candidates.push((ResolveStrategy::EscrowRebuild, c));
    }
    if let Some(c) = query.borrow_price_ucr {
        if query.caller_credit_ucr >= cfg.credit_floor_ucr {
            candidates.push((ResolveStrategy::BorrowRequired, c));
        }
    }

    // Tie-break order mirrors insertion order: Executor < Escrow < Borrow.
    // A tied borrow never beats a local rebuild — minimises laundering surface.
    let best = match candidates.into_iter().min_by_key(|(_, cost)| *cost) {
        Some(b) => b,
        None => {
            // E6 — No-credits fallback.
            return match cfg.no_credit_fallback {
                NoCreditFallback::NoFallback => {
                    Err(ResolveError::NoFeasibleStrategy(query.fragment_id.clone()))
                }
                NoCreditFallback::DegradeToFree => Ok(ResolveDecision {
                    fragment_id: query.fragment_id.clone(),
                    strategy: ResolveStrategy::UseFree,
                    cost_ucr: 0,
                    derived_provenance: ResolveStrategy::UseFree.derived_provenance(),
                }),
            };
        }
    };

    Ok(ResolveDecision {
        fragment_id: query.fragment_id.clone(),
        strategy: best.0,
        cost_ucr: best.1,
        derived_provenance: best.0.derived_provenance(),
    })
}

/// Composition-aware batch resolve. Each query is evaluated independently;
/// callers merge the per-fragment provenance via `SourceProvenance::taint_all`.
pub fn resolve_batch(
    cfg: &ResolveSelectorConfig,
    queries: &[ResolveQuery],
) -> Result<Vec<ResolveDecision>, ResolveError> {
    queries.iter().map(|q| resolve(cfg, q)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled_cfg() -> ResolveSelectorConfig {
        ResolveSelectorConfig {
            cheaper_of_enabled: true,
            ..Default::default()
        }
    }

    fn query() -> ResolveQuery {
        ResolveQuery {
            fragment_id: "f1".into(),
            free_available: false,
            caller_credit_ucr: 0,
            executor_cost_ucr: None,
            escrow_cost_ucr: None,
            borrow_price_ucr: None,
        }
    }

    #[test]
    fn disabled_selector_errors() {
        let cfg = ResolveSelectorConfig::default();
        assert_eq!(resolve(&cfg, &query()).unwrap_err(), ResolveError::Disabled);
    }

    #[test]
    fn free_available_takes_absolute_priority() {
        let cfg = enabled_cfg();
        let q = ResolveQuery {
            free_available: true,
            executor_cost_ucr: Some(1),
            escrow_cost_ucr: Some(1),
            borrow_price_ucr: Some(1),
            caller_credit_ucr: 1_000,
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::UseFree);
        assert_eq!(d.cost_ucr, 0);
        assert_eq!(d.derived_provenance, SourceProvenance::MintedFree);
    }

    #[test]
    fn miss_picks_cheapest_rebuild_route() {
        let cfg = enabled_cfg();
        let q = ResolveQuery {
            executor_cost_ucr: Some(50),
            escrow_cost_ucr: Some(30),
            borrow_price_ucr: Some(80),
            caller_credit_ucr: 1_000,
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::EscrowRebuild);
        assert_eq!(d.cost_ucr, 30);
        assert_eq!(d.derived_provenance, SourceProvenance::RebuiltEscrow);
    }

    #[test]
    fn no_credits_drops_borrow_candidate() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 100,
            ..Default::default()
        };
        let q = ResolveQuery {
            executor_cost_ucr: Some(50),
            escrow_cost_ucr: Some(40),
            borrow_price_ucr: Some(10),
            caller_credit_ucr: 1,
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::EscrowRebuild);
        assert_eq!(d.cost_ucr, 40);
    }

    #[test]
    fn executor_direct_chosen_when_only_candidate() {
        let cfg = enabled_cfg();
        let q = ResolveQuery {
            executor_cost_ucr: Some(99),
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::ExecutorDirect);
        assert_eq!(d.derived_provenance, SourceProvenance::RebuiltExecutor);
    }

    #[test]
    fn no_feasible_strategy_errors() {
        let cfg = enabled_cfg();
        assert_eq!(
            resolve(&cfg, &query()).unwrap_err(),
            ResolveError::NoFeasibleStrategy("f1".into())
        );
    }

    #[test]
    fn borrow_is_cheapest_but_requires_credit_floor() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 500,
            ..Default::default()
        };
        let q = ResolveQuery {
            executor_cost_ucr: Some(50),
            borrow_price_ucr: Some(10),
            caller_credit_ucr: 500,
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::BorrowRequired);
        assert_eq!(d.cost_ucr, 10);
        assert_eq!(d.derived_provenance, SourceProvenance::BorrowedRequired);
    }

    #[test]
    fn batch_resolves_per_fragment_independently() {
        let cfg = enabled_cfg();
        let qs = vec![
            ResolveQuery {
                fragment_id: "a".into(),
                free_available: true,
                ..query()
            },
            ResolveQuery {
                fragment_id: "b".into(),
                executor_cost_ucr: Some(10),
                borrow_price_ucr: Some(1),
                caller_credit_ucr: 100,
                ..query()
            },
        ];
        let out = resolve_batch(&cfg, &qs).unwrap();
        assert_eq!(out[0].strategy, ResolveStrategy::UseFree);
        assert_eq!(out[1].strategy, ResolveStrategy::BorrowRequired);
    }

    #[test]
    fn provenance_mapping_is_total() {
        use ResolveStrategy::*;
        assert_eq!(UseFree.derived_provenance(), SourceProvenance::MintedFree);
        assert_eq!(
            ExecutorDirect.derived_provenance(),
            SourceProvenance::RebuiltExecutor
        );
        assert_eq!(
            EscrowRebuild.derived_provenance(),
            SourceProvenance::RebuiltEscrow
        );
        assert_eq!(
            BorrowRequired.derived_provenance(),
            SourceProvenance::BorrowedRequired
        );
    }

    // ── E6: no-credits fallback ──────────────────────────────────────────

    #[test]
    fn e6_no_fallback_still_errors_on_empty_candidates() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 1_000,
            no_credit_fallback: NoCreditFallback::NoFallback,
            ..Default::default()
        };
        let q = ResolveQuery {
            borrow_price_ucr: Some(10),
            caller_credit_ucr: 0,
            ..query()
        };
        assert_eq!(
            resolve(&cfg, &q).unwrap_err(),
            ResolveError::NoFeasibleStrategy("f1".into())
        );
    }

    #[test]
    fn e6_degrade_to_free_synthesises_use_free_when_no_candidates() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 1_000,
            no_credit_fallback: NoCreditFallback::DegradeToFree,
            ..Default::default()
        };
        let q = ResolveQuery {
            borrow_price_ucr: Some(10),
            caller_credit_ucr: 0,
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::UseFree);
        assert_eq!(d.cost_ucr, 0);
        assert_eq!(d.derived_provenance, SourceProvenance::MintedFree);
    }

    #[test]
    fn e6_fallback_not_triggered_when_candidate_available() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            no_credit_fallback: NoCreditFallback::DegradeToFree,
            ..Default::default()
        };
        let q = ResolveQuery {
            executor_cost_ucr: Some(20),
            ..query()
        };
        let d = resolve(&cfg, &q).unwrap();
        assert_eq!(d.strategy, ResolveStrategy::ExecutorDirect);
    }
}
