//! Drift observability — Drift #I.
//!
//! Lock-free `AtomicU64` counters + a fixed-bucket histogram for bond
//! outcome distribution, plus per-outcome counters sized for Prometheus
//! export without pulling in the full client (the host registry does the
//! encoding; this crate only owns the gauge surface).
//!
//! No float, no wall clock. Buckets are fixed-size const arrays so the
//! histogram is deterministic across replays.

use std::sync::atomic::{AtomicU64, Ordering};

/// Integer bps thresholds. `BUCKET_UPPER_BPS[i]` is the inclusive upper edge
/// of the `i`-th bucket; the final bucket (index = BUCKET_COUNT - 1) absorbs
/// any value above the last threshold, matching Prometheus `+Inf`.
pub const BUCKET_UPPER_BPS: [u32; 7] = [99, 499, 999, 2_499, 4_999, 9_999, u32::MAX];
pub const BUCKET_COUNT: usize = BUCKET_UPPER_BPS.len();

/// A monotonically increasing counter. Internally an `AtomicU64`.
#[derive(Debug, Default)]
pub struct MetricCounter(AtomicU64);

impl MetricCounter {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    pub fn inc(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub fn add(&self, delta: u64) -> u64 {
        self.0.fetch_add(delta, Ordering::Relaxed) + delta
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Fixed-bucket histogram over bps values. Lock-free: each bucket + the sum
/// are independent `AtomicU64`s. Readers observe per-bucket counts; absolute
/// consistency across buckets within a single sample is not guaranteed and
/// not needed for Prometheus-style aggregation.
#[derive(Debug, Default)]
pub struct BpsHistogram {
    buckets: [MetricCounter; BUCKET_COUNT],
    sum_bps: MetricCounter,
    count: MetricCounter,
}

impl BpsHistogram {
    pub const fn new() -> Self {
        Self {
            buckets: [
                MetricCounter::new(),
                MetricCounter::new(),
                MetricCounter::new(),
                MetricCounter::new(),
                MetricCounter::new(),
                MetricCounter::new(),
                MetricCounter::new(),
            ],
            sum_bps: MetricCounter::new(),
            count: MetricCounter::new(),
        }
    }

    /// Record one sample. `drift_bps` is clamped by bucket assignment, but
    /// the sum stores the raw value (capped at `u64::MAX`).
    pub fn observe(&self, drift_bps: u32) {
        let idx = Self::bucket_index(drift_bps);
        self.buckets[idx].inc();
        self.sum_bps.add(u64::from(drift_bps));
        self.count.inc();
    }

    fn bucket_index(drift_bps: u32) -> usize {
        for (i, &upper) in BUCKET_UPPER_BPS.iter().enumerate() {
            if drift_bps <= upper {
                return i;
            }
        }
        BUCKET_COUNT - 1
    }

    pub fn snapshot(&self) -> BpsHistogramSnapshot {
        let mut buckets = [0u64; BUCKET_COUNT];
        for (i, b) in self.buckets.iter().enumerate() {
            buckets[i] = b.get();
        }
        BpsHistogramSnapshot {
            buckets,
            sum_bps: self.sum_bps.get(),
            count: self.count.get(),
        }
    }
}

/// Immutable snapshot of a `BpsHistogram`. Cheap to clone + send across threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BpsHistogramSnapshot {
    pub buckets: [u64; BUCKET_COUNT],
    pub sum_bps: u64,
    pub count: u64,
}

/// Drift gauges owned at the DriftBondLedger call site. Instances live for
/// the process lifetime; the ledger stores one, every call-site increments
/// the same instance. No lock, no interior mutation beyond atomics.
#[derive(Debug, Default)]
pub struct DriftMetrics {
    pub posts_total: MetricCounter,
    pub resolves_total: MetricCounter,
    pub outcome_admitted: MetricCounter,
    pub outcome_warn_only: MetricCounter,
    pub outcome_bond_covered: MetricCounter,
    pub outcome_shortfall: MetricCounter,
    pub outcome_hard_ceiling_deny: MetricCounter,
    pub rejected_self_resolution: MetricCounter,
    pub rejected_hard_ceiling: MetricCounter,
    pub rejected_amount_below: MetricCounter,
    pub bonded_units_total: MetricCounter,
    pub slashed_units_total: MetricCounter,
    pub premium_units_total: MetricCounter,
    pub drift_bps: BpsHistogram,
}

impl DriftMetrics {
    pub const fn new() -> Self {
        Self {
            posts_total: MetricCounter::new(),
            resolves_total: MetricCounter::new(),
            outcome_admitted: MetricCounter::new(),
            outcome_warn_only: MetricCounter::new(),
            outcome_bond_covered: MetricCounter::new(),
            outcome_shortfall: MetricCounter::new(),
            outcome_hard_ceiling_deny: MetricCounter::new(),
            rejected_self_resolution: MetricCounter::new(),
            rejected_hard_ceiling: MetricCounter::new(),
            rejected_amount_below: MetricCounter::new(),
            bonded_units_total: MetricCounter::new(),
            slashed_units_total: MetricCounter::new(),
            premium_units_total: MetricCounter::new(),
            drift_bps: BpsHistogram::new(),
        }
    }

    pub fn snapshot(&self) -> DriftMetricsSnapshot {
        DriftMetricsSnapshot {
            posts_total: self.posts_total.get(),
            resolves_total: self.resolves_total.get(),
            outcome_admitted: self.outcome_admitted.get(),
            outcome_warn_only: self.outcome_warn_only.get(),
            outcome_bond_covered: self.outcome_bond_covered.get(),
            outcome_shortfall: self.outcome_shortfall.get(),
            outcome_hard_ceiling_deny: self.outcome_hard_ceiling_deny.get(),
            rejected_self_resolution: self.rejected_self_resolution.get(),
            rejected_hard_ceiling: self.rejected_hard_ceiling.get(),
            rejected_amount_below: self.rejected_amount_below.get(),
            bonded_units_total: self.bonded_units_total.get(),
            slashed_units_total: self.slashed_units_total.get(),
            premium_units_total: self.premium_units_total.get(),
            drift_bps: self.drift_bps.snapshot(),
        }
    }
}

/// Snapshot of `DriftMetrics` at a point in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DriftMetricsSnapshot {
    pub posts_total: u64,
    pub resolves_total: u64,
    pub outcome_admitted: u64,
    pub outcome_warn_only: u64,
    pub outcome_bond_covered: u64,
    pub outcome_shortfall: u64,
    pub outcome_hard_ceiling_deny: u64,
    pub rejected_self_resolution: u64,
    pub rejected_hard_ceiling: u64,
    pub rejected_amount_below: u64,
    pub bonded_units_total: u64,
    pub slashed_units_total: u64,
    pub premium_units_total: u64,
    pub drift_bps: BpsHistogramSnapshot,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_cover_full_range() {
        assert_eq!(BUCKET_COUNT, 7);
        assert_eq!(BUCKET_UPPER_BPS[BUCKET_COUNT - 1], u32::MAX);
    }

    #[test]
    fn histogram_assigns_correct_bucket() {
        assert_eq!(BpsHistogram::bucket_index(0), 0);
        assert_eq!(BpsHistogram::bucket_index(99), 0);
        assert_eq!(BpsHistogram::bucket_index(100), 1);
        assert_eq!(BpsHistogram::bucket_index(499), 1);
        assert_eq!(BpsHistogram::bucket_index(500), 2);
        assert_eq!(BpsHistogram::bucket_index(10_000), 6);
        assert_eq!(BpsHistogram::bucket_index(u32::MAX), 6);
    }

    #[test]
    fn histogram_observe_updates_sum_and_count() {
        let h = BpsHistogram::new();
        h.observe(50);
        h.observe(250);
        h.observe(10_000);
        let s = h.snapshot();
        assert_eq!(s.count, 3);
        assert_eq!(s.sum_bps, 10_300);
        assert_eq!(s.buckets[0], 1);
        assert_eq!(s.buckets[1], 1);
        assert_eq!(s.buckets[6], 1);
    }

    #[test]
    fn metrics_snapshot_initially_zero() {
        let m = DriftMetrics::new();
        let s = m.snapshot();
        assert_eq!(s, DriftMetricsSnapshot::default());
    }

    #[test]
    fn metrics_increments_land_in_snapshot() {
        let m = DriftMetrics::new();
        m.posts_total.inc();
        m.resolves_total.add(2);
        m.outcome_shortfall.inc();
        m.drift_bps.observe(1_234);
        let s = m.snapshot();
        assert_eq!(s.posts_total, 1);
        assert_eq!(s.resolves_total, 2);
        assert_eq!(s.outcome_shortfall, 1);
        assert_eq!(s.drift_bps.count, 1);
        assert_eq!(s.drift_bps.buckets[3], 1); // 1_000..=2_499
    }

    #[test]
    fn counters_are_monotonic() {
        let c = MetricCounter::new();
        let before = c.get();
        c.inc();
        c.add(5);
        assert!(c.get() >= before);
        assert_eq!(c.get(), 6);
    }

    #[test]
    fn snapshot_is_cheap_to_clone() {
        let s1 = DriftMetricsSnapshot::default();
        let s2 = s1;
        assert_eq!(s1, s2);
    }
}
