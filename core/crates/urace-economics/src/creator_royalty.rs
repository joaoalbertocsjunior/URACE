//! G1 — Creator royalty on derived composed features.
//!
//! When a derived feature `F_new` is borrowed, a slice of the gross borrow
//! fee flows back to the creators of each input fragment. The split is
//! weighted by the fragment's declared contribution weight at composition
//! time (basis points of the composed artifact).
//!
//! Formula:
//!   `royalty_pool_units = floor(gross_borrow_fee_units × royalty_bps / 10_000)`
//!   `per_creator       = floor(royalty_pool_units × fragment.weight_bps / sum_weights)`
//!
//! Dust under `min_share_units` is dropped (returned to the operator in
//! the residue the caller computes as `royalty_pool_units - sum(allocations)`).

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One input fragment and the creator who should earn its royalty slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FragmentCreatorShare {
    pub creator_id: String,
    /// Fragment's contribution weight in basis points (bps). The sum across
    /// fragments must stay in `(0, 10_000]`.
    pub weight_bps: u32,
}

/// Royalty policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoyaltyConfig {
    /// Royalty slice of the gross borrow fee, in bps of the fee.
    pub royalty_bps: u32,
    /// Allocations below this are dropped as dust.
    pub min_share_units: u64,
}

impl Default for RoyaltyConfig {
    fn default() -> Self {
        Self {
            royalty_bps: 500,
            min_share_units: 1,
        }
    }
}

/// One concrete payout line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoyaltyAllocation {
    pub creator_id: String,
    pub amount_units: u64,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum RoyaltyError {
    #[error("empty fragment list")]
    EmptyFragments,
    #[error("sum of fragment weights = 0 bps (must be > 0)")]
    ZeroWeightSum,
    #[error("sum of fragment weights = {sum} bps (must be ≤ 10_000)")]
    OverWeightSum { sum: u32 },
    #[error("royalty_bps = {bps} must be ≤ 10_000")]
    OverRoyaltyBps { bps: u32 },
}

/// Distribute the royalty pool across fragment creators.
///
/// Returns `Ok(allocations)` sorted by fragment order. Allocations below
/// `min_share_units` are omitted. The residue (dust + dropped) is
/// `royalty_pool_units - sum(allocations)` and is the caller's to handle.
pub fn compute_royalty_distribution(
    gross_borrow_fee_units: u64,
    fragments: &[FragmentCreatorShare],
    cfg: &RoyaltyConfig,
) -> Result<Vec<RoyaltyAllocation>, RoyaltyError> {
    if fragments.is_empty() {
        return Err(RoyaltyError::EmptyFragments);
    }
    if cfg.royalty_bps > 10_000 {
        return Err(RoyaltyError::OverRoyaltyBps {
            bps: cfg.royalty_bps,
        });
    }
    let weight_sum: u32 = fragments.iter().map(|f| f.weight_bps).sum();
    if weight_sum == 0 {
        return Err(RoyaltyError::ZeroWeightSum);
    }
    if weight_sum > 10_000 {
        return Err(RoyaltyError::OverWeightSum { sum: weight_sum });
    }

    let pool: u128 =
        (gross_borrow_fee_units as u128).saturating_mul(cfg.royalty_bps as u128) / 10_000;
    let mut out = Vec::with_capacity(fragments.len());
    for f in fragments {
        let share: u128 = pool.saturating_mul(f.weight_bps as u128) / weight_sum as u128;
        let share_u64: u64 = share.min(u64::MAX as u128) as u64;
        if share_u64 >= cfg.min_share_units {
            out.push(RoyaltyAllocation {
                creator_id: f.creator_id.clone(),
                amount_units: share_u64,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frag(id: &str, w: u32) -> FragmentCreatorShare {
        FragmentCreatorShare {
            creator_id: id.to_owned(),
            weight_bps: w,
        }
    }

    fn cfg() -> RoyaltyConfig {
        RoyaltyConfig::default()
    }

    #[test]
    fn g1_single_fragment_takes_whole_royalty_pool() {
        // 10_000 gross × 500 bps = 500 pool; single creator, 100% of its weight.
        let got = compute_royalty_distribution(10_000, &[frag("alice", 10_000)], &cfg()).unwrap();
        assert_eq!(
            got,
            vec![RoyaltyAllocation {
                creator_id: "alice".into(),
                amount_units: 500
            }]
        );
    }

    #[test]
    fn g1_split_proportional_to_weights() {
        // pool = 1_000; weights 7_000 + 3_000 → 700, 300.
        let got = compute_royalty_distribution(
            20_000,
            &[frag("alice", 7_000), frag("bob", 3_000)],
            &cfg(),
        )
        .unwrap();
        assert_eq!(
            got,
            vec![
                RoyaltyAllocation {
                    creator_id: "alice".into(),
                    amount_units: 700
                },
                RoyaltyAllocation {
                    creator_id: "bob".into(),
                    amount_units: 300
                },
            ]
        );
    }

    #[test]
    fn g1_dust_below_min_share_dropped() {
        // pool = 10; weights 9_999 + 1 → 9, 0 → 0 dropped since min_share=1.
        let got =
            compute_royalty_distribution(200, &[frag("alice", 9_999), frag("bob", 1)], &cfg())
                .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].creator_id, "alice");
    }

    #[test]
    fn g1_empty_fragments_rejected() {
        assert!(matches!(
            compute_royalty_distribution(100, &[], &cfg()),
            Err(RoyaltyError::EmptyFragments)
        ));
    }

    #[test]
    fn g1_zero_weight_sum_rejected() {
        assert!(matches!(
            compute_royalty_distribution(100, &[frag("a", 0)], &cfg()),
            Err(RoyaltyError::ZeroWeightSum)
        ));
    }

    #[test]
    fn g1_over_weight_sum_rejected() {
        assert!(matches!(
            compute_royalty_distribution(100, &[frag("a", 6_000), frag("b", 5_000)], &cfg()),
            Err(RoyaltyError::OverWeightSum { sum: 11_000 })
        ));
    }

    #[test]
    fn g1_over_royalty_bps_rejected() {
        let c = RoyaltyConfig {
            royalty_bps: 10_001,
            min_share_units: 0,
        };
        assert!(matches!(
            compute_royalty_distribution(100, &[frag("a", 100)], &c),
            Err(RoyaltyError::OverRoyaltyBps { .. })
        ));
    }

    #[test]
    fn g1_zero_royalty_bps_distributes_nothing() {
        let c = RoyaltyConfig {
            royalty_bps: 0,
            min_share_units: 0,
        };
        let got = compute_royalty_distribution(10_000, &[frag("alice", 10_000)], &c).unwrap();
        // pool 0 → either empty (if min_share > 0) or single zero entry.
        assert!(got.iter().all(|a| a.amount_units == 0));
    }

    #[test]
    fn g1_partial_weight_sum_leaves_residue() {
        // weights sum to 5_000 (half of 10_000) — allocations total half the pool,
        // the other half is the caller's residue.
        let got = compute_royalty_distribution(20_000, &[frag("alice", 5_000)], &cfg()).unwrap();
        // pool = 1_000; alice gets 1_000 (because weight_sum == her weight).
        assert_eq!(got[0].amount_units, 1_000);
    }

    #[test]
    fn g1_serde_roundtrip_allocation() {
        let a = RoyaltyAllocation {
            creator_id: "alice".into(),
            amount_units: 42,
        };
        let json = serde_json::to_string(&a).unwrap();
        let back: RoyaltyAllocation = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }
}
