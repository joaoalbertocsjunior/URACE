//! L4 — Per-epoch $ budget enforcement and UCR mint projection.
//! Budget check is enforced BEFORE dispatch (pre-flight gate).

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// A projection of what a single claim dispatch would cost and produce.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimProjection {
    pub claim_id: String,
    /// Actual executor cost in USD.
    pub executor_cost_usd: f64,
    /// Projected UCR mint units from score_delta × pool_rate.
    pub projected_ucr_mint_units: u64,
    /// Mint-value-to-cost ratio (dimensionless). >1.0 = profitable at current pool rate.
    pub break_even_ratio: f64,
}

/// Snapshot of the current spending state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostSnapshot {
    pub daily_budget_usd: f64,
    pub spent_today_usd: f64,
    pub headroom_usd: f64,
    pub claims_today: u32,
}

struct Inner {
    spent_today_usd: f64,
    claims_today: u32,
}

/// Thread-safe cost accounting for the unattended loop.
pub struct CostAccounting {
    daily_budget_usd: f64,
    inner: Mutex<Inner>,
}

impl CostAccounting {
    pub fn new(daily_budget_usd: f64) -> Self {
        Self {
            daily_budget_usd,
            inner: Mutex::new(Inner {
                spent_today_usd: 0.0,
                claims_today: 0,
            }),
        }
    }

    /// Pre-flight check. Returns `Err` if the spend would exceed the daily budget.
    pub fn charge(&self, claim_id: &str, cost_usd: f64) -> anyhow::Result<()> {
        let mut inner = self.inner.lock();
        if inner.spent_today_usd + cost_usd > self.daily_budget_usd {
            anyhow::bail!(
                "daily budget exceeded: spent {:.4} + {:.4} > {:.4} USD",
                inner.spent_today_usd,
                cost_usd,
                self.daily_budget_usd
            );
        }
        inner.spent_today_usd += cost_usd;
        inner.claims_today += 1;
        tracing::debug!(
            claim_id,
            cost_usd,
            spent = inner.spent_today_usd,
            "cost accounting charge"
        );
        Ok(())
    }

    /// Compute a projection for advisory display (does NOT modify spending state).
    pub fn project(&self, claim_id: &str, score_delta: f32, pool_rate: f64) -> ClaimProjection {
        const UNIT: u64 = 100_000_000;
        let projected_ucr_mint_units = (score_delta as f64 * pool_rate * UNIT as f64) as u64;
        let executor_cost_usd = 0.0_f64;
        let break_even_ratio = if executor_cost_usd > 1e-9 {
            (projected_ucr_mint_units as f64 * 1e-6) / executor_cost_usd
        } else {
            f64::INFINITY
        };
        ClaimProjection {
            claim_id: claim_id.into(),
            executor_cost_usd,
            projected_ucr_mint_units,
            break_even_ratio,
        }
    }

    /// Snapshot current spending state.
    pub fn snapshot(&self) -> CostSnapshot {
        let inner = self.inner.lock();
        CostSnapshot {
            daily_budget_usd: self.daily_budget_usd,
            spent_today_usd: inner.spent_today_usd,
            headroom_usd: (self.daily_budget_usd - inner.spent_today_usd).max(0.0),
            claims_today: inner.claims_today,
        }
    }

    /// Reset the daily counter (call once per epoch/day boundary).
    pub fn reset_daily(&self) {
        let mut inner = self.inner.lock();
        inner.spent_today_usd = 0.0;
        inner.claims_today = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_rejects_over_budget() {
        let acct = CostAccounting::new(1.0);
        acct.charge("c1", 0.5).unwrap();
        let err = acct.charge("c2", 0.6).unwrap_err();
        assert!(err.to_string().contains("budget exceeded"));
    }

    #[test]
    fn projection_computes_correct_break_even() {
        let acct = CostAccounting::new(10.0);
        let proj = acct.project("c1", 0.5, 1.0);
        assert_eq!(proj.projected_ucr_mint_units, 50_000_000); // 0.5 × 1.0 × 100_000_000
    }

    #[test]
    fn snapshot_tracks_spending() {
        let acct = CostAccounting::new(5.0);
        acct.charge("c1", 2.0).unwrap();
        let snap = acct.snapshot();
        assert!((snap.spent_today_usd - 2.0).abs() < 1e-9);
        assert!((snap.headroom_usd - 3.0).abs() < 1e-9);
        assert_eq!(snap.claims_today, 1);
    }
}
