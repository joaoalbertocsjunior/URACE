//! Cycle 29 — Sprint 233: KPI ingestion from source roots.
use std::collections::HashMap;
use urace_benchmarking::{KpiDashboard, KpiIngester};

#[test]
fn kpi_ingester_returns_empty_on_missing_dirs() {
    let dashboard = KpiIngester::ingest_from_sources(&[]);
    assert!(dashboard.metrics.is_empty());
}

#[test]
fn kpi_ingester_reads_kpi_json() {
    let dir = tempfile::tempdir().unwrap();
    let kpi_path = dir.path().join("kpi.json");
    let kpi: HashMap<&str, f64> = [("test_pass_rate", 0.95), ("coverage_pct", 82.0)]
        .iter()
        .cloned()
        .collect();
    std::fs::write(&kpi_path, serde_json::to_string(&kpi).unwrap()).unwrap();

    let dashboard = KpiIngester::ingest_from_sources(&[dir.path().to_path_buf()]);
    assert!(
        (dashboard
            .metrics
            .get("test_pass_rate")
            .copied()
            .unwrap_or(0.0)
            - 0.95)
            .abs()
            < 1e-9
    );
    assert!(
        (dashboard
            .metrics
            .get("coverage_pct")
            .copied()
            .unwrap_or(0.0)
            - 82.0)
            .abs()
            < 1e-9
    );
}

#[test]
fn kpi_ingester_reads_coverage_json() {
    let dir = tempfile::tempdir().unwrap();
    let cov: serde_json::Value = serde_json::json!({ "line_coverage": 77.5 });
    std::fs::write(
        dir.path().join("coverage.json"),
        serde_json::to_string(&cov).unwrap(),
    )
    .unwrap();

    let dashboard = KpiIngester::ingest_from_sources(&[dir.path().to_path_buf()]);
    assert!(
        (dashboard
            .metrics
            .get("line_coverage")
            .copied()
            .unwrap_or(0.0)
            - 77.5)
            .abs()
            < 1e-9
    );
}

#[test]
fn kpi_ingester_records_source_paths() {
    let dir = tempfile::tempdir().unwrap();
    let kpi: HashMap<&str, f64> = [("x", 1.0)].iter().cloned().collect();
    std::fs::write(
        dir.path().join("kpi.json"),
        serde_json::to_string(&kpi).unwrap(),
    )
    .unwrap();

    let dashboard = KpiIngester::ingest_from_sources(&[dir.path().to_path_buf()]);
    assert!(!dashboard.sources_ingested.is_empty());
}

#[test]
fn kpi_dashboard_merges_multiple_roots() {
    let d1 = tempfile::tempdir().unwrap();
    let d2 = tempfile::tempdir().unwrap();
    let m1: HashMap<&str, f64> = [("alpha", 1.0)].iter().cloned().collect();
    let m2: HashMap<&str, f64> = [("beta", 2.0)].iter().cloned().collect();
    std::fs::write(
        d1.path().join("kpi.json"),
        serde_json::to_string(&m1).unwrap(),
    )
    .unwrap();
    std::fs::write(
        d2.path().join("kpi.json"),
        serde_json::to_string(&m2).unwrap(),
    )
    .unwrap();

    let dashboard =
        KpiIngester::ingest_from_sources(&[d1.path().to_path_buf(), d2.path().to_path_buf()]);
    assert!(dashboard.metrics.contains_key("alpha"));
    assert!(dashboard.metrics.contains_key("beta"));
}
