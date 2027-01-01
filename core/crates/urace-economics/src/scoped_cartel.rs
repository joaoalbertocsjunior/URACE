//! H10 — Scope-pinned cartel graph + collateral ledger.
//!
//! The existing `CollusionGraph` is global: signals observed on the
//! free-rail (`EconomyScope::MetaOnly`) accumulate into the same edge
//! set as paid-rail (`EconomyScope::Required`), so colluders in free
//! verifiers taint paid verifiers by edge inheritance.
//!
//! This module pins both artefacts per scope:
//!
//!   - `ScopedCollusionGraph` wraps two `CollusionGraph` instances
//!     (`meta`, `required`) and routes record / query calls through a
//!     `EconomyScope` argument. Cross-scope reads are supported for the
//!     composed-vector detector in `composed_vector.rs`, but writes
//!     are always scope-local.
//!
//!   - `ScopeCollateralRegistry` keeps `locked_units[peer_id]` per scope
//!     so a Required slash cannot touch MetaOnly-only stake (there is
//!     none — MetaOnly peers never post UCR collateral) and a MetaOnly
//!     finding cannot seize Required collateral unless the composed
//!     detector in H11 confirms the paid side.
//!
//! Pure-policy: no I/O, no settlement side effects. Callers own slashing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_config::CollusionWeights;
use urace_types::EconomyScope;

use crate::collusion_graph::{CartelFinding, CollusionError, CollusionGraph, CollusionSignal};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ScopedCollusionGraph {
    pub meta: CollusionGraph,
    pub required: CollusionGraph,
}

impl ScopedCollusionGraph {
    pub fn new() -> Self {
        Self::default()
    }

    fn graph_mut(&mut self, scope: EconomyScope) -> &mut CollusionGraph {
        match scope {
            EconomyScope::MetaOnly => &mut self.meta,
            EconomyScope::Required => &mut self.required,
        }
    }

    pub fn graph(&self, scope: EconomyScope) -> &CollusionGraph {
        match scope {
            EconomyScope::MetaOnly => &self.meta,
            EconomyScope::Required => &self.required,
        }
    }

    /// Record a signal into the graph for `scope` only. Free-rail
    /// evidence never writes to the paid-rail graph.
    pub fn record_signal(
        &mut self,
        scope: EconomyScope,
        u1: &str,
        u2: &str,
        signal: CollusionSignal,
        weights: &CollusionWeights,
    ) -> Result<(), CollusionError> {
        self.graph_mut(scope).record_signal(u1, u2, signal, weights)
    }

    /// Per-scope cartel check. Returns `None` on clean components in
    /// that scope. Cross-scope composition is left to the H11 detector.
    pub fn check_cartel(
        &self,
        scope: EconomyScope,
        user: &str,
        weights: &CollusionWeights,
    ) -> Option<CartelFinding> {
        self.graph(scope).check_cartel(user, weights)
    }

    /// Max pairwise edge weight for `user` under `scope` (0.0 if none).
    /// Exposed so H11 can read both scopes without a second graph lookup.
    pub fn max_pairwise(&self, scope: EconomyScope, user: &str) -> f64 {
        self.graph(scope).max_pairwise_weight_in_component(user)
    }
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum CollateralError {
    #[error("empty peer_id")]
    EmptyPeerId,
    #[error(
        "insufficient collateral for peer `{peer_id}` on `{scope:?}`: have {have}, need {need}"
    )]
    Insufficient {
        peer_id: String,
        scope: EconomyScope,
        have: u64,
        need: u64,
    },
    #[error("MetaOnly collateral deposit refused: free-rail does not accept UCR stake")]
    MetaOnlyDepositRefused,
}

/// Per-scope collateral ledger. MetaOnly peers never deposit UCR — the
/// free-rail penalty is rep-meta decay (see `consumption_rep.rs`) not
/// stake slashing. `deposit` therefore rejects MetaOnly; `slash` is a
/// no-op for MetaOnly and a real deduction for Required.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ScopeCollateralRegistry {
    required: BTreeMap<String, u64>,
}

impl ScopeCollateralRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Deposit UCR collateral for `peer_id` on `scope`. Always refused
    /// for MetaOnly — free-rail is rep-only.
    pub fn deposit(
        &mut self,
        peer_id: &str,
        scope: EconomyScope,
        units: u64,
    ) -> Result<(), CollateralError> {
        if peer_id.is_empty() {
            return Err(CollateralError::EmptyPeerId);
        }
        match scope {
            EconomyScope::MetaOnly => Err(CollateralError::MetaOnlyDepositRefused),
            EconomyScope::Required => {
                *self.required.entry(peer_id.to_owned()).or_default() += units;
                Ok(())
            }
        }
    }

    pub fn balance(&self, peer_id: &str, scope: EconomyScope) -> u64 {
        match scope {
            EconomyScope::MetaOnly => 0,
            EconomyScope::Required => *self.required.get(peer_id).unwrap_or(&0),
        }
    }

    /// Scope-pinned slash. MetaOnly is a documented no-op and returns
    /// `Ok(0)` — callers that need a real penalty on MetaOnly must apply
    /// it through `ConsumptionRepLedger`, not here.
    pub fn slash(
        &mut self,
        peer_id: &str,
        scope: EconomyScope,
        units: u64,
    ) -> Result<u64, CollateralError> {
        if peer_id.is_empty() {
            return Err(CollateralError::EmptyPeerId);
        }
        match scope {
            EconomyScope::MetaOnly => Ok(0),
            EconomyScope::Required => {
                let bal = self.required.get(peer_id).copied().unwrap_or(0);
                if bal < units {
                    return Err(CollateralError::Insufficient {
                        peer_id: peer_id.to_owned(),
                        scope,
                        have: bal,
                        need: units,
                    });
                }
                self.required.insert(peer_id.to_owned(), bal - units);
                Ok(units)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collusion_graph::CollusionSignal;

    fn w() -> CollusionWeights {
        CollusionWeights::default()
    }

    #[test]
    fn h10_meta_signal_does_not_write_required_graph() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "alice",
            "bob",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        assert!((g.max_pairwise(EconomyScope::MetaOnly, "alice") - 1.00).abs() < 1e-9);
        assert_eq!(g.max_pairwise(EconomyScope::Required, "alice"), 0.0);
    }

    #[test]
    fn h10_required_signal_does_not_write_meta_graph() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "alice",
            "bob",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        assert!((g.max_pairwise(EconomyScope::Required, "alice") - 1.00).abs() < 1e-9);
        assert_eq!(g.max_pairwise(EconomyScope::MetaOnly, "alice"), 0.0);
    }

    #[test]
    fn h10_per_scope_check_cartel_isolated() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        assert!(g.check_cartel(EconomyScope::MetaOnly, "a", &w()).is_some());
        assert!(g.check_cartel(EconomyScope::Required, "a", &w()).is_none());
    }

    #[test]
    fn h10_collateral_meta_deposit_refused() {
        let mut r = ScopeCollateralRegistry::new();
        let err = r
            .deposit("alice", EconomyScope::MetaOnly, 1_000)
            .unwrap_err();
        assert_eq!(err, CollateralError::MetaOnlyDepositRefused);
    }

    #[test]
    fn h10_collateral_required_deposit_accumulates() {
        let mut r = ScopeCollateralRegistry::new();
        r.deposit("alice", EconomyScope::Required, 1_000).unwrap();
        r.deposit("alice", EconomyScope::Required, 500).unwrap();
        assert_eq!(r.balance("alice", EconomyScope::Required), 1_500);
        assert_eq!(r.balance("alice", EconomyScope::MetaOnly), 0);
    }

    #[test]
    fn h10_collateral_slash_meta_noop() {
        let mut r = ScopeCollateralRegistry::new();
        // MetaOnly slash is defined no-op; returns 0.
        assert_eq!(r.slash("alice", EconomyScope::MetaOnly, 1_000).unwrap(), 0);
    }

    #[test]
    fn h10_collateral_slash_required_deducts() {
        let mut r = ScopeCollateralRegistry::new();
        r.deposit("alice", EconomyScope::Required, 1_000).unwrap();
        let took = r.slash("alice", EconomyScope::Required, 250).unwrap();
        assert_eq!(took, 250);
        assert_eq!(r.balance("alice", EconomyScope::Required), 750);
    }

    #[test]
    fn h10_collateral_slash_insufficient_rejected() {
        let mut r = ScopeCollateralRegistry::new();
        r.deposit("alice", EconomyScope::Required, 100).unwrap();
        let err = r.slash("alice", EconomyScope::Required, 500).unwrap_err();
        assert!(matches!(err, CollateralError::Insufficient { .. }));
    }

    #[test]
    fn h10_collateral_empty_peer_rejected() {
        let mut r = ScopeCollateralRegistry::new();
        assert_eq!(
            r.deposit("", EconomyScope::Required, 100).unwrap_err(),
            CollateralError::EmptyPeerId
        );
        assert_eq!(
            r.slash("", EconomyScope::Required, 100).unwrap_err(),
            CollateralError::EmptyPeerId
        );
    }

    #[test]
    fn h10_serde_roundtrip_scoped_graph() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        g.record_signal(
            EconomyScope::Required,
            "c",
            "d",
            CollusionSignal::CoFunding,
            &w(),
        )
        .unwrap();
        let j = serde_json::to_string(&g).unwrap();
        let back: ScopedCollusionGraph = serde_json::from_str(&j).unwrap();
        assert!((back.max_pairwise(EconomyScope::MetaOnly, "a") - 1.00).abs() < 1e-9);
        assert!(back.max_pairwise(EconomyScope::Required, "c") > 0.0);
    }

    #[test]
    fn h10_serde_roundtrip_collateral() {
        let mut r = ScopeCollateralRegistry::new();
        r.deposit("alice", EconomyScope::Required, 1_234).unwrap();
        let j = serde_json::to_string(&r).unwrap();
        let back: ScopeCollateralRegistry = serde_json::from_str(&j).unwrap();
        assert_eq!(back.balance("alice", EconomyScope::Required), 1_234);
    }

    #[test]
    fn h10_graph_accessor_returns_scope_local() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        assert_eq!(g.graph(EconomyScope::Required).edge_count(), 1);
        assert_eq!(g.graph(EconomyScope::MetaOnly).edge_count(), 0);
    }
}
