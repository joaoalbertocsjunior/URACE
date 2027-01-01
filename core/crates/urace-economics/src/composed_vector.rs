//! H11 — Composed cartel + sybil vector detector.
//!
//! Independent sybil defences (pubkey binding, subnet rate-limit, IP
//! bucket) and independent cartel defences (`CollusionGraph`,
//! `IpBucketGuard`, `vote_dampening`) each catch a single-axis attack.
//! An adversary can stay under both thresholds while still winning by
//! combining them:
//!
//!   1. Register `sybil_count` distinct pubkeys (each under the subnet
//!      rate-limit window),
//!   2. Coordinate those identities so the strongest pairwise edge in
//!      the collusion graph is below the solo cartel threshold but
//!      still high enough to signal joint purpose.
//!
//! This module adds the joined gate: a verifier whose own sybil cluster
//! size crosses `min_sybil_count` AND whose max pairwise edge in either
//! scope crosses `cartel_floor` is flagged as a *composed* attacker.
//! Each axis alone may be benign; the simultaneous crossing is not.
//!
//! The policy is configurable: callers can require both axes to cross
//! in the **same** scope (`SameScope`) or in **any** scope (`AnyScope`)
//! for a positive finding. Required-rail is the usual high-stakes
//! target, so `SameScope { EconomyScope::Required }` is the default
//! for mint-side gates; the free-rail is checked with `SameScope {
//! EconomyScope::MetaOnly }` when the VerifierRewardLedger (H9) pays
//! rep-meta credit.
//!
//! Pure-policy: no state, caller owns slash + denylist side effects.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_config::CollusionWeights;
use urace_types::EconomyScope;

use crate::scoped_cartel::ScopedCollusionGraph;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposedPolicy {
    /// Both axes must cross in the same scope.
    SameScope(EconomyScope),
    /// Either scope's cartel weight counts; sybil cluster is global
    /// (`sybil_count` counts distinct identities attributed to one
    /// natural operator, regardless of scope).
    AnyScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposedVectorConfig {
    /// Sybil cluster size threshold. Default 3 — one identity is not a
    /// sybil, two is noise, three is pattern.
    pub min_sybil_count: usize,
    /// Fractional of the solo cartel threshold at which the joined
    /// signal fires. 0.6 means: if the edge is 60% of solo-cartel
    /// weight AND sybil count is crossed, flag. Lower = stricter.
    pub cartel_floor_fraction: u32,
    pub policy: ComposedPolicy,
}

impl Default for ComposedVectorConfig {
    fn default() -> Self {
        Self {
            min_sybil_count: 3,
            cartel_floor_fraction: 60, // 60 basis-points-of-100
            policy: ComposedPolicy::SameScope(EconomyScope::Required),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ComposedVectorError {
    #[error("empty verifier_id")]
    EmptyVerifierId,
    #[error("cartel_floor_fraction must be ≤ 100, got {0}")]
    InvalidFraction(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComposedCartelFinding {
    pub verifier_id: String,
    pub sybil_count: usize,
    pub cartel_scope: EconomyScope,
    pub max_pairwise_weight: f64,
    pub floor_used: f64,
}

/// Fire a composed finding when sybil + cartel both cross under `policy`.
///
/// `sybil_count` is the caller-computed count of distinct identities
/// attributed to the same natural operator (via pubkey birth-time
/// clustering, IP cohort, or an off-ledger attestation — caller owns
/// that signal; this module only joins it with the cartel axis).
pub fn composed_cartel_check(
    verifier_id: &str,
    graphs: &ScopedCollusionGraph,
    sybil_count: usize,
    weights: &CollusionWeights,
    cfg: &ComposedVectorConfig,
) -> Result<Option<ComposedCartelFinding>, ComposedVectorError> {
    if verifier_id.is_empty() {
        return Err(ComposedVectorError::EmptyVerifierId);
    }
    if cfg.cartel_floor_fraction > 100 {
        return Err(ComposedVectorError::InvalidFraction(
            cfg.cartel_floor_fraction,
        ));
    }
    if sybil_count < cfg.min_sybil_count {
        return Ok(None);
    }
    let floor = weights.cartel_threshold * (cfg.cartel_floor_fraction as f64 / 100.0);
    let (scopes_to_check, must_match_policy_scope) = match cfg.policy {
        ComposedPolicy::SameScope(s) => (vec![s], Some(s)),
        ComposedPolicy::AnyScope => (vec![EconomyScope::MetaOnly, EconomyScope::Required], None),
    };
    let mut best: Option<(EconomyScope, f64)> = None;
    for s in scopes_to_check {
        let w = graphs.max_pairwise(s, verifier_id);
        if w >= floor && best.map(|(_, bw)| w > bw).unwrap_or(true) {
            best = Some((s, w));
        }
    }
    if let Some((scope, w)) = best {
        if let Some(required) = must_match_policy_scope {
            if scope != required {
                return Ok(None);
            }
        }
        return Ok(Some(ComposedCartelFinding {
            verifier_id: verifier_id.to_owned(),
            sybil_count,
            cartel_scope: scope,
            max_pairwise_weight: w,
            floor_used: floor,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collusion_graph::CollusionSignal;

    fn w() -> CollusionWeights {
        CollusionWeights::default()
    }

    fn cfg_required() -> ComposedVectorConfig {
        ComposedVectorConfig::default()
    }

    fn cfg_anyscope() -> ComposedVectorConfig {
        ComposedVectorConfig {
            policy: ComposedPolicy::AnyScope,
            ..Default::default()
        }
    }

    #[test]
    fn h11_sybil_only_not_flagged() {
        // 3 sybils but no cartel edge.
        let g = ScopedCollusionGraph::new();
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg_required()).unwrap();
        assert!(out.is_none());
    }

    #[test]
    fn h11_cartel_only_not_flagged() {
        // Edge crosses solo threshold but sybil_count below min.
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 1, &w(), &cfg_required()).unwrap();
        assert!(out.is_none());
    }

    #[test]
    fn h11_both_axes_crossed_flagged() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg_required())
            .unwrap()
            .unwrap();
        assert_eq!(out.verifier_id, "a");
        assert_eq!(out.sybil_count, 3);
        assert_eq!(out.cartel_scope, EconomyScope::Required);
        assert!(out.max_pairwise_weight >= 1.00);
    }

    #[test]
    fn h11_below_solo_but_above_floor_still_flags() {
        // PayeeOverlap (0.30) is below solo threshold (0.75) but above
        // the 60% composed floor (0.45? → actually 0.75*0.6=0.45; 0.30
        // is below). Use PayeeOverlap + CoFunding = 0.55 which crosses.
        let mut g = ScopedCollusionGraph::new();
        let ww = w();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::PayeeOverlap,
            &ww,
        )
        .unwrap();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::CoFunding,
            &ww,
        )
        .unwrap();
        // 0.30 + 0.25 = 0.55, floor = 0.75 * 0.6 = 0.45, so flagged.
        let out = composed_cartel_check("a", &g, 3, &ww, &cfg_required())
            .unwrap()
            .unwrap();
        assert!(out.max_pairwise_weight >= 0.55 - 1e-9);
    }

    #[test]
    fn h11_same_scope_meta_edge_not_flagged_when_policy_is_required() {
        // Cartel in MetaOnly only — Required policy must ignore it.
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg_required()).unwrap();
        assert!(out.is_none());
    }

    #[test]
    fn h11_anyscope_flags_meta_edge() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg_anyscope())
            .unwrap()
            .unwrap();
        assert_eq!(out.cartel_scope, EconomyScope::MetaOnly);
    }

    #[test]
    fn h11_anyscope_picks_stronger_scope() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::MetaOnly,
            "a",
            "b",
            CollusionSignal::PayeeOverlap, // 0.30
            &w(),
        )
        .unwrap();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody, // 1.00
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg_anyscope())
            .unwrap()
            .unwrap();
        // Required is stronger (1.00 > 0.30) so that's the scope reported.
        assert_eq!(out.cartel_scope, EconomyScope::Required);
    }

    #[test]
    fn h11_below_min_sybil_short_circuits() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let out = composed_cartel_check("a", &g, 2, &w(), &cfg_required()).unwrap();
        assert!(out.is_none());
    }

    #[test]
    fn h11_empty_verifier_rejected() {
        let g = ScopedCollusionGraph::new();
        let err = composed_cartel_check("", &g, 3, &w(), &cfg_required()).unwrap_err();
        assert_eq!(err, ComposedVectorError::EmptyVerifierId);
    }

    #[test]
    fn h11_invalid_fraction_rejected() {
        let g = ScopedCollusionGraph::new();
        let mut cfg = cfg_required();
        cfg.cartel_floor_fraction = 150;
        let err = composed_cartel_check("a", &g, 3, &w(), &cfg).unwrap_err();
        assert!(matches!(err, ComposedVectorError::InvalidFraction(150)));
    }

    #[test]
    fn h11_default_config_matches_spec() {
        let cfg = ComposedVectorConfig::default();
        assert_eq!(cfg.min_sybil_count, 3);
        assert_eq!(cfg.cartel_floor_fraction, 60);
        assert_eq!(
            cfg.policy,
            ComposedPolicy::SameScope(EconomyScope::Required)
        );
    }

    #[test]
    fn h11_serde_roundtrip_config() {
        let cfg = ComposedVectorConfig::default();
        let j = serde_json::to_string(&cfg).unwrap();
        let back: ComposedVectorConfig = serde_json::from_str(&j).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn h11_lower_floor_catches_weaker_edges() {
        // PayeeOverlap alone is 0.30. Default floor 60% × 0.75 = 0.45
        // (not caught). Drop floor to 30% × 0.75 = 0.225 — caught.
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::PayeeOverlap,
            &w(),
        )
        .unwrap();
        let mut cfg = cfg_required();
        cfg.cartel_floor_fraction = 30;
        let out = composed_cartel_check("a", &g, 3, &w(), &cfg).unwrap();
        assert!(out.is_some());
    }

    #[test]
    fn h11_finding_carries_floor_for_audit() {
        let mut g = ScopedCollusionGraph::new();
        g.record_signal(
            EconomyScope::Required,
            "a",
            "b",
            CollusionSignal::SharedCustody,
            &w(),
        )
        .unwrap();
        let f = composed_cartel_check("a", &g, 3, &w(), &cfg_required())
            .unwrap()
            .unwrap();
        // Default floor = 0.75 × 0.60 = 0.45
        assert!((f.floor_used - 0.45).abs() < 1e-9);
    }

    #[test]
    fn h11_no_cartel_in_requested_scope_not_flagged() {
        let g = ScopedCollusionGraph::new();
        let out = composed_cartel_check("a", &g, 10, &w(), &cfg_required()).unwrap();
        assert!(out.is_none());
    }
}
