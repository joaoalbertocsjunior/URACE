//! Lightweight, atomic metrics for the context loader.
//!
//! The loader runs on the hot path of every executor invocation; a full
//! Prometheus registry would add linker weight and a dependency we do not
//! need. Instead we expose a tiny, all-`AtomicU64`-backed [`ContextMetrics`]
//! type whose counters can be lifted into any outer metrics registry via a
//! simple snapshot. Everything is thread-safe, lock-free, and
//! fail-closed-compatible (counters only increase, so a replay never
//! produces a smaller value than a live run).

use std::sync::atomic::{AtomicU64, Ordering};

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

/// Snapshot of all context metrics at a point in time. Values are `u64`
/// copies — there is no shared state after snapshotting, so this is cheap
/// to pass across threads for export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContextMetricsSnapshot {
    pub load_total: u64,
    pub load_ok: u64,
    pub load_rejected: u64,
    pub sanitizer_rejections: u64,
    pub budget_rejections: u64,
    pub signature_failures: u64,
    pub revocation_denies: u64,
    pub revision_regressions: u64,
    pub drift_clean: u64,
    pub drift_warn: u64,
    pub drift_require_bond: u64,
    pub drift_deny: u64,
    pub prompt_assembled: u64,
    pub prompt_aggregate_overflow: u64,
}

/// Loader-side metrics. Instances live for the process lifetime; the loader
/// stores one, every subsystem that reports from it borrows the same
/// instance. No lock, no interior mutation beyond atomics.
#[derive(Debug, Default)]
pub struct ContextMetrics {
    pub load_total: MetricCounter,
    pub load_ok: MetricCounter,
    pub load_rejected: MetricCounter,
    pub sanitizer_rejections: MetricCounter,
    pub budget_rejections: MetricCounter,
    pub signature_failures: MetricCounter,
    pub revocation_denies: MetricCounter,
    pub revision_regressions: MetricCounter,
    pub drift_clean: MetricCounter,
    pub drift_warn: MetricCounter,
    pub drift_require_bond: MetricCounter,
    pub drift_deny: MetricCounter,
    pub prompt_assembled: MetricCounter,
    pub prompt_aggregate_overflow: MetricCounter,
}

impl ContextMetrics {
    pub const fn new() -> Self {
        Self {
            load_total: MetricCounter::new(),
            load_ok: MetricCounter::new(),
            load_rejected: MetricCounter::new(),
            sanitizer_rejections: MetricCounter::new(),
            budget_rejections: MetricCounter::new(),
            signature_failures: MetricCounter::new(),
            revocation_denies: MetricCounter::new(),
            revision_regressions: MetricCounter::new(),
            drift_clean: MetricCounter::new(),
            drift_warn: MetricCounter::new(),
            drift_require_bond: MetricCounter::new(),
            drift_deny: MetricCounter::new(),
            prompt_assembled: MetricCounter::new(),
            prompt_aggregate_overflow: MetricCounter::new(),
        }
    }

    pub fn snapshot(&self) -> ContextMetricsSnapshot {
        ContextMetricsSnapshot {
            load_total: self.load_total.get(),
            load_ok: self.load_ok.get(),
            load_rejected: self.load_rejected.get(),
            sanitizer_rejections: self.sanitizer_rejections.get(),
            budget_rejections: self.budget_rejections.get(),
            signature_failures: self.signature_failures.get(),
            revocation_denies: self.revocation_denies.get(),
            revision_regressions: self.revision_regressions.get(),
            drift_clean: self.drift_clean.get(),
            drift_warn: self.drift_warn.get(),
            drift_require_bond: self.drift_require_bond.get(),
            drift_deny: self.drift_deny.get(),
            prompt_assembled: self.prompt_assembled.get(),
            prompt_aggregate_overflow: self.prompt_aggregate_overflow.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_defaults_to_zero() {
        let c = MetricCounter::new();
        assert_eq!(c.get(), 0);
    }

    #[test]
    fn counter_increments_monotonically() {
        let c = MetricCounter::new();
        assert_eq!(c.inc(), 1);
        assert_eq!(c.inc(), 2);
        assert_eq!(c.add(10), 12);
        assert_eq!(c.get(), 12);
    }

    #[test]
    fn metrics_snapshot_initially_zero() {
        let m = ContextMetrics::new();
        assert_eq!(m.snapshot(), ContextMetricsSnapshot::default());
    }

    #[test]
    fn metrics_snapshot_reflects_increments() {
        let m = ContextMetrics::new();
        m.load_total.inc();
        m.load_ok.inc();
        m.drift_require_bond.add(3);
        let s = m.snapshot();
        assert_eq!(s.load_total, 1);
        assert_eq!(s.load_ok, 1);
        assert_eq!(s.drift_require_bond, 3);
        // Untouched fields stay zero.
        assert_eq!(s.load_rejected, 0);
    }

    #[test]
    fn snapshot_is_cheap_to_clone() {
        let s1 = ContextMetricsSnapshot::default();
        let s2 = s1;
        assert_eq!(s1, s2);
    }
}
