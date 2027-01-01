//! G9 — Governance capture guard: vUCR-meta cartel dampening.
//!
//! vUCR-meta (voting power earned on the MetaOnly rail) is cheap to
//! accumulate — it has no USDC price floor. A single whale, or a cartel of
//! coordinated accounts, could capture governance by aggregating enough
//! raw vUCR-meta.
//!
//! G9 installs two complementary dampeners:
//!   1. **Quadratic** per-voter weight: `effective = isqrt(raw)` so a whale
//!      with 10_000 raw gets 100 effective, not 10_000. Whales still beat
//!      peasants but at a sub-linear rate.
//!   2. **Cluster cap**: per `cluster_id`, the aggregate effective weight
//!      cannot exceed `max_cluster_bps` of the global effective weight. If
//!      it does, the cluster's weights are scaled down proportionally so
//!      the cap is exactly met.
//!
//! Pure policy: the caller owns cluster assignment (sybil graph, KYC
//! bucket, IP group, whatever) and the vote-tally side effects. This
//! module only answers "given these raw samples, what effective weight
//! should each voter get?".

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoteSample {
    pub voter_id: String,
    pub raw_v_meta: u64,
    /// Cluster this voter belongs to. `None` → singleton cluster of one.
    pub cluster_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DampeningConfig {
    /// If true, apply `isqrt` before cluster-capping (quadratic voting).
    /// If false, raw weight is used.
    pub use_quadratic: bool,
    /// Per-cluster hard ceiling on effective weight, in bps of total.
    /// 10_000 = no cap. Default 3_000 = any one cluster ≤ 30% of vote.
    pub max_cluster_bps: u32,
}

impl Default for DampeningConfig {
    fn default() -> Self {
        Self {
            use_quadratic: true,
            max_cluster_bps: 3_000,
        }
    }
}

impl DampeningConfig {
    /// H15 — Build a scope-aware `DampeningConfig` whose cluster cap is
    /// pulled from `scope_policy::vote_dampening_cluster_cap_bps(scope)`.
    ///
    /// Required (default 2_000 bps = 20%) is strictly stricter than MetaOnly
    /// (default 3_000 bps = 30%) because paid-rail votes bind real funds.
    pub fn for_scope(scope: urace_types::EconomyScope) -> Self {
        Self {
            use_quadratic: true,
            max_cluster_bps: crate::scope_policy::vote_dampening_cluster_cap_bps(scope),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DampedVote {
    pub voter_id: String,
    pub effective_weight: u64,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum DampeningError {
    #[error("max_cluster_bps = {bps} must be ≤ 10_000")]
    OverClusterCap { bps: u32 },
    #[error("empty voter identifier")]
    EmptyVoter,
}

/// Integer square root (u128 → u64) using Newton's method. Deterministic
/// and overflow-safe; the result fits in u64 whenever `n ≤ u128::MAX`.
fn isqrt(n: u128) -> u64 {
    if n == 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x.min(u64::MAX as u128) as u64
}

/// Compute damped effective weights for every sample.
pub fn compute_damped_weights(
    samples: &[VoteSample],
    cfg: &DampeningConfig,
) -> Result<Vec<DampedVote>, DampeningError> {
    if cfg.max_cluster_bps > 10_000 {
        return Err(DampeningError::OverClusterCap {
            bps: cfg.max_cluster_bps,
        });
    }
    for s in samples {
        if s.voter_id.is_empty() {
            return Err(DampeningError::EmptyVoter);
        }
    }

    // Step 1: per-voter post-quadratic weight.
    let base: Vec<u64> = samples
        .iter()
        .map(|s| {
            if cfg.use_quadratic {
                isqrt(s.raw_v_meta as u128)
            } else {
                s.raw_v_meta
            }
        })
        .collect();

    // Step 2: cluster totals.
    let mut cluster_total: BTreeMap<String, u128> = BTreeMap::new();
    for (i, s) in samples.iter().enumerate() {
        let key = s
            .cluster_id
            .clone()
            .unwrap_or_else(|| format!("__singleton__{}", s.voter_id));
        *cluster_total.entry(key).or_insert(0) += base[i] as u128;
    }
    let grand_total: u128 = base.iter().map(|&x| x as u128).sum();

    // Step 3: per-cluster scale factor (numerator, denominator). Factor < 1
    // only when cluster is over the cap. Target: `C' / (G - C + C') == cap`
    // → `C' = cap * (G - C) / (10_000 - cap)`.
    let cap_bps = cfg.max_cluster_bps as u128;
    let mut cluster_scale: BTreeMap<String, (u128, u128)> = BTreeMap::new();
    for (cid, c_total) in &cluster_total {
        if grand_total == 0 || cap_bps >= 10_000 {
            cluster_scale.insert(cid.clone(), (1, 1));
            continue;
        }
        let c_bps = c_total.saturating_mul(10_000) / grand_total;
        if c_bps <= cap_bps {
            cluster_scale.insert(cid.clone(), (1, 1));
        } else {
            let rest = grand_total - c_total;
            let target = cap_bps.saturating_mul(rest) / (10_000 - cap_bps);
            cluster_scale.insert(cid.clone(), (target, *c_total));
        }
    }

    // Step 4: apply scale.
    let mut out = Vec::with_capacity(samples.len());
    for (i, s) in samples.iter().enumerate() {
        let key = s
            .cluster_id
            .clone()
            .unwrap_or_else(|| format!("__singleton__{}", s.voter_id));
        let (num, den) = cluster_scale.get(&key).copied().unwrap_or((1, 1));
        let scaled = (base[i] as u128).saturating_mul(num) / den.max(1);
        out.push(DampedVote {
            voter_id: s.voter_id.clone(),
            effective_weight: scaled.min(u64::MAX as u128) as u64,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, raw: u64, cluster: Option<&str>) -> VoteSample {
        VoteSample {
            voter_id: id.into(),
            raw_v_meta: raw,
            cluster_id: cluster.map(|s| s.into()),
        }
    }

    #[test]
    fn g9_isqrt_sanity() {
        assert_eq!(isqrt(0), 0);
        assert_eq!(isqrt(1), 1);
        assert_eq!(isqrt(100), 10);
        assert_eq!(isqrt(10_000), 100);
        assert_eq!(isqrt(10_001), 100);
    }

    #[test]
    fn g9_quadratic_whale_dampened() {
        let cfg = DampeningConfig {
            use_quadratic: true,
            max_cluster_bps: 10_000,
        };
        // Whale 10_000 → 100; peasant 1 → 1. Whale advantage goes from 10_000× to 100×.
        let got = compute_damped_weights(
            &[sample("whale", 10_000, None), sample("peasant", 1, None)],
            &cfg,
        )
        .unwrap();
        assert_eq!(got[0].effective_weight, 100);
        assert_eq!(got[1].effective_weight, 1);
    }

    #[test]
    fn g9_non_quadratic_leaves_raw() {
        let cfg = DampeningConfig {
            use_quadratic: false,
            max_cluster_bps: 10_000,
        };
        let got = compute_damped_weights(
            &[sample("whale", 10_000, None), sample("peasant", 1, None)],
            &cfg,
        )
        .unwrap();
        assert_eq!(got[0].effective_weight, 10_000);
        assert_eq!(got[1].effective_weight, 1);
    }

    #[test]
    fn g9_cluster_cap_clamps_cartel() {
        // Cartel (3 members, raw 100 each → sqrt 10 each, total 30) vs one honest voter (raw 100 → 10).
        // Grand total 40; cartel is 30/40 = 75%. Cap at 30% (3_000 bps) → cartel scaled down.
        let cfg = DampeningConfig {
            use_quadratic: true,
            max_cluster_bps: 3_000,
        };
        let got = compute_damped_weights(
            &[
                sample("a1", 100, Some("cartel")),
                sample("a2", 100, Some("cartel")),
                sample("a3", 100, Some("cartel")),
                sample("honest", 100, None),
            ],
            &cfg,
        )
        .unwrap();
        // Each cartel member before scale: 10. Scale = 3_000 / 7_500 = 0.4.
        // After scale each ≈ 4.
        let cartel_total: u64 = got[..3].iter().map(|v| v.effective_weight).sum();
        let honest: u64 = got[3].effective_weight;
        // Cartel aggregate ≤ 30% of new total within integer precision.
        let total = cartel_total + honest;
        assert!(
            cartel_total * 10_000 <= 3_000 * total + 10,
            "cartel {} / {}",
            cartel_total,
            total
        );
        assert_eq!(honest, 10);
    }

    #[test]
    fn g9_no_cluster_id_means_singleton_each() {
        // Without cluster_id, each voter is their own cluster → cap can only
        // bite if a single voter alone exceeds the cap.
        let cfg = DampeningConfig {
            use_quadratic: true,
            max_cluster_bps: 3_000,
        };
        // One whale with sqrt 100 vs 10 peasants with sqrt 1 each. Grand 110.
        // Whale alone is 100/110 = 90.9% > 30%. Must be scaled.
        let mut samples = vec![sample("whale", 10_000, None)];
        for i in 0..10 {
            samples.push(sample(&format!("p{}", i), 1, None));
        }
        let got = compute_damped_weights(&samples, &cfg).unwrap();
        let whale = got[0].effective_weight;
        let peasants: u64 = got[1..].iter().map(|v| v.effective_weight).sum();
        let total = whale + peasants;
        assert!(
            whale * 10_000 <= 3_000 * total + 10,
            "whale {} / {}",
            whale,
            total
        );
    }

    #[test]
    fn g9_empty_input_yields_empty_output() {
        let cfg = DampeningConfig::default();
        let got = compute_damped_weights(&[], &cfg).unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn g9_all_zero_raw_yields_zero_weights() {
        let cfg = DampeningConfig::default();
        let got =
            compute_damped_weights(&[sample("a", 0, None), sample("b", 0, None)], &cfg).unwrap();
        assert!(got.iter().all(|v| v.effective_weight == 0));
    }

    #[test]
    fn g9_over_cluster_bps_rejected() {
        let cfg = DampeningConfig {
            use_quadratic: true,
            max_cluster_bps: 10_001,
        };
        assert!(matches!(
            compute_damped_weights(&[sample("a", 1, None)], &cfg),
            Err(DampeningError::OverClusterCap { .. })
        ));
    }

    #[test]
    fn g9_empty_voter_rejected() {
        let cfg = DampeningConfig::default();
        assert!(matches!(
            compute_damped_weights(&[sample("", 1, None)], &cfg),
            Err(DampeningError::EmptyVoter)
        ));
    }

    #[test]
    fn g9_full_cap_is_identity() {
        // max_cluster_bps = 10_000 → no cap ever triggers.
        let cfg = DampeningConfig {
            use_quadratic: false,
            max_cluster_bps: 10_000,
        };
        let got = compute_damped_weights(
            &[sample("a", 7, Some("same")), sample("b", 3, Some("same"))],
            &cfg,
        )
        .unwrap();
        assert_eq!(got[0].effective_weight, 7);
        assert_eq!(got[1].effective_weight, 3);
    }

    #[test]
    fn g9_cluster_exactly_at_cap_not_scaled() {
        // Cluster = 30 (3×10). Seven honest singletons × raw 100 → sqrt 10 each.
        // Grand = 100. Cluster "c" = 3_000 bps exact; each singleton = 1_000 bps < cap.
        let cfg = DampeningConfig {
            use_quadratic: true,
            max_cluster_bps: 3_000,
        };
        let mut samples = vec![
            sample("a", 100, Some("c")),
            sample("b", 100, Some("c")),
            sample("c", 100, Some("c")),
        ];
        for i in 0..7 {
            samples.push(sample(&format!("h{}", i), 100, None));
        }
        let got = compute_damped_weights(&samples, &cfg).unwrap();
        assert_eq!(got[0].effective_weight, 10);
        assert_eq!(got[3].effective_weight, 10);
    }

    #[test]
    fn g9_serde_roundtrip_sample() {
        let s = sample("alice", 42, Some("x"));
        let json = serde_json::to_string(&s).unwrap();
        let back: VoteSample = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn h15_for_scope_pulls_scope_policy_caps() {
        use urace_types::EconomyScope;
        let req = DampeningConfig::for_scope(EconomyScope::Required);
        let meta = DampeningConfig::for_scope(EconomyScope::MetaOnly);
        assert_eq!(req.max_cluster_bps, 2_000);
        assert_eq!(meta.max_cluster_bps, 3_000);
        assert!(req.max_cluster_bps < meta.max_cluster_bps);
        assert!(req.use_quadratic && meta.use_quadratic);
    }
}
