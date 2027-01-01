//! Phase 0d.19 — IntentMetrics sink + drift detector.
//!
//! Every stage of the intake pipeline emits a counter: prompts received,
//! parses admitted/rejected (keyed by reason), reparse drift incidents,
//! dispatches, commits, failures, rollbacks, collateral charged/slashed.
//!
//! The metrics *facade* is a trait so the crate stays dep-free; a reference
//! [`InMemoryMetrics`] sink backs tests and the single-node runtime. A
//! Prometheus adapter lives downstream in `urace-metrics` and plugs in via
//! this same trait.
//!
//! The [`DriftDetector`] watches per-epoch counts and emits a [`DriftAlert`]
//! when the current-epoch rate exceeds the baseline by a configurable
//! multiplier — a cheap first line of defense against spam bursts.

use parking_lot::RwLock;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ParseRejectReason {
    Unparseable,
    BlockedVerb,
    CatalogMismatch,
    DuplicateNonce,
    Expired,
    InsufficientCollateral,
    QuorumDivergent,
    PromptInjection,
    ScopeMismatch,
    CompositionExcess,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Metric {
    PromptsReceived,
    ParsesAdmitted,
    ParsesRejected(ParseRejectReason),
    DryRunFailed,
    ReparseDriftIncidents,
    IntentsDispatched,
    IntentsCommitted,
    IntentsFailed,
    RollbacksEmitted,
    CollateralCharged,
    CollateralSlashed,
}

impl Metric {
    pub fn label(&self) -> String {
        match self {
            Metric::PromptsReceived => "prompts_received".into(),
            Metric::ParsesAdmitted => "parses_admitted".into(),
            Metric::ParsesRejected(r) => format!("parses_rejected::{r:?}"),
            Metric::DryRunFailed => "dry_run_failed".into(),
            Metric::ReparseDriftIncidents => "reparse_drift_incidents".into(),
            Metric::IntentsDispatched => "intents_dispatched".into(),
            Metric::IntentsCommitted => "intents_committed".into(),
            Metric::IntentsFailed => "intents_failed".into(),
            Metric::RollbacksEmitted => "rollbacks_emitted".into(),
            Metric::CollateralCharged => "collateral_charged".into(),
            Metric::CollateralSlashed => "collateral_slashed".into(),
        }
    }
}

pub trait MetricsSink: Send + Sync {
    fn incr(&self, metric: Metric, by: u64);
    fn observe(&self, metric: Metric, value: u64);
    fn snapshot(&self) -> BTreeMap<String, u64>;
}

#[derive(Debug, Default)]
pub struct InMemoryMetrics {
    counters: RwLock<BTreeMap<String, u64>>,
    observations: RwLock<BTreeMap<String, Vec<u64>>>,
}

impl InMemoryMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, metric: Metric) -> u64 {
        self.counters
            .read()
            .get(&metric.label())
            .copied()
            .unwrap_or(0)
    }

    pub fn observations_of(&self, metric: Metric) -> Vec<u64> {
        self.observations
            .read()
            .get(&metric.label())
            .cloned()
            .unwrap_or_default()
    }
}

impl MetricsSink for InMemoryMetrics {
    fn incr(&self, metric: Metric, by: u64) {
        let mut w = self.counters.write();
        let entry = w.entry(metric.label()).or_insert(0);
        *entry = entry.saturating_add(by);
    }

    fn observe(&self, metric: Metric, value: u64) {
        let mut w = self.observations.write();
        w.entry(metric.label()).or_default().push(value);
    }

    fn snapshot(&self) -> BTreeMap<String, u64> {
        self.counters.read().clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftAlert {
    pub metric_label: String,
    pub baseline: u64,
    pub observed: u64,
    pub tolerance_milli: u32,
}

#[derive(Debug)]
pub struct DriftDetector {
    metric: Metric,
    baseline: u64,
    tolerance_milli: u32,
    observed_in_epoch: u64,
}

impl DriftDetector {
    /// `baseline`: expected per-epoch count. `tolerance_milli`: allowed multiplier in
    /// milli-units above baseline before an alert fires (e.g. 1500 = 1.5×).
    pub fn new(metric: Metric, baseline: u64, tolerance_milli: u32) -> Self {
        Self {
            metric,
            baseline,
            tolerance_milli,
            observed_in_epoch: 0,
        }
    }

    pub fn metric(&self) -> Metric {
        self.metric
    }

    pub fn observed(&self) -> u64 {
        self.observed_in_epoch
    }

    pub fn record(&mut self, n: u64) {
        self.observed_in_epoch = self.observed_in_epoch.saturating_add(n);
    }

    /// Returns `Some(DriftAlert)` if observed > baseline × tolerance_milli / 1000.
    pub fn check(&self) -> Option<DriftAlert> {
        let threshold = self.baseline.saturating_mul(self.tolerance_milli as u64) / 1000;
        if self.observed_in_epoch > threshold {
            Some(DriftAlert {
                metric_label: self.metric.label(),
                baseline: self.baseline,
                observed: self.observed_in_epoch,
                tolerance_milli: self.tolerance_milli,
            })
        } else {
            None
        }
    }

    pub fn reset_epoch(&mut self) {
        self.observed_in_epoch = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_label_is_stable() {
        assert_eq!(Metric::PromptsReceived.label(), "prompts_received");
        assert_eq!(
            Metric::ParsesRejected(ParseRejectReason::DuplicateNonce).label(),
            "parses_rejected::DuplicateNonce"
        );
    }

    #[test]
    fn incr_accumulates() {
        let m = InMemoryMetrics::new();
        m.incr(Metric::PromptsReceived, 1);
        m.incr(Metric::PromptsReceived, 3);
        assert_eq!(m.get(Metric::PromptsReceived), 4);
    }

    #[test]
    fn distinct_metrics_are_isolated() {
        let m = InMemoryMetrics::new();
        m.incr(Metric::PromptsReceived, 5);
        m.incr(Metric::IntentsCommitted, 1);
        assert_eq!(m.get(Metric::PromptsReceived), 5);
        assert_eq!(m.get(Metric::IntentsCommitted), 1);
        assert_eq!(m.get(Metric::IntentsDispatched), 0);
    }

    #[test]
    fn observations_append_in_order() {
        let m = InMemoryMetrics::new();
        m.observe(Metric::CollateralCharged, 100);
        m.observe(Metric::CollateralCharged, 250);
        assert_eq!(m.observations_of(Metric::CollateralCharged), vec![100, 250]);
    }

    #[test]
    fn snapshot_reflects_current_counters() {
        let m = InMemoryMetrics::new();
        m.incr(Metric::RollbacksEmitted, 2);
        let s = m.snapshot();
        assert_eq!(s.get("rollbacks_emitted").copied(), Some(2));
    }

    #[test]
    fn counter_saturates_on_overflow() {
        let m = InMemoryMetrics::new();
        m.incr(Metric::PromptsReceived, u64::MAX - 1);
        m.incr(Metric::PromptsReceived, 100);
        assert_eq!(m.get(Metric::PromptsReceived), u64::MAX);
    }

    #[test]
    fn drift_detector_quiet_under_threshold() {
        let mut d = DriftDetector::new(Metric::ParsesAdmitted, 100, 1500);
        d.record(140);
        assert_eq!(d.check(), None);
    }

    #[test]
    fn drift_detector_alerts_over_threshold() {
        let mut d = DriftDetector::new(Metric::ParsesAdmitted, 100, 1500);
        d.record(160);
        let alert = d.check().expect("alert");
        assert_eq!(alert.observed, 160);
        assert_eq!(alert.baseline, 100);
    }

    #[test]
    fn drift_detector_resets_each_epoch() {
        let mut d = DriftDetector::new(Metric::ParsesAdmitted, 100, 1500);
        d.record(200);
        assert!(d.check().is_some());
        d.reset_epoch();
        assert_eq!(d.observed(), 0);
        assert!(d.check().is_none());
    }

    #[test]
    fn drift_detector_zero_baseline_any_observation_alerts() {
        let mut d = DriftDetector::new(Metric::ReparseDriftIncidents, 0, 1000);
        d.record(1);
        assert!(d.check().is_some());
    }
}
