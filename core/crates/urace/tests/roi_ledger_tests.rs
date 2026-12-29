//! Cycle 29 — Sprint 235: ROI ledger append and aggregation.
use urace_ledger::{RoiEntry, RoiLedger};

#[test]
fn roi_ledger_starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl"));
    assert_eq!(ledger.contribution_count(), 0);
    assert_eq!(ledger.total_roi(), None);
}

#[test]
fn record_and_retrieve_entry() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl"));
    let entry = RoiEntry::new("c1", "g1", 10.0, 1.5);
    ledger.record_contribution(&entry).unwrap();
    assert_eq!(ledger.contribution_count(), 1);
}

#[test]
fn total_roi_single_entry() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl")).with_value_weight(100.0);
    // quality_delta=2.0, cost=10.0, weight=100 → ROI = (2.0*100)/10.0 = 20.0
    ledger
        .record_contribution(&RoiEntry::new("c1", "g1", 10.0, 2.0))
        .unwrap();
    let roi = ledger.total_roi().unwrap();
    assert!((roi - 20.0).abs() < 1e-9, "expected 20.0, got {roi}");
}

#[test]
fn total_roi_multiple_entries() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl")).with_value_weight(100.0);
    ledger
        .record_contribution(&RoiEntry::new("c1", "g1", 10.0, 1.0))
        .unwrap();
    ledger
        .record_contribution(&RoiEntry::new("c2", "g1", 10.0, 3.0))
        .unwrap();
    // total_value = (1+3)*100 = 400, total_cost = 20 → ROI = 20.0
    let roi = ledger.total_roi().unwrap();
    assert!((roi - 20.0).abs() < 1e-9);
}

#[test]
fn roi_zero_cost_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl"));
    ledger
        .record_contribution(&RoiEntry::new("c1", "g1", 0.0, 1.0))
        .unwrap();
    assert_eq!(ledger.total_roi(), None);
}

#[test]
fn roi_entry_with_kpi_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = RoiLedger::open(dir.path().join("roi.jsonl"));
    let entry = RoiEntry::new("c1", "g1", 5.0, 1.0).with_kpi("test_pass_rate", 0.95);
    ledger.record_contribution(&entry).unwrap();
    let entries = ledger.entries();
    assert_eq!(
        entries[0].kpi_improvement.get("test_pass_rate").copied(),
        Some(0.95)
    );
}
