# Sprint 233 — KPI auto-ingestion pipeline from attached sources

**Date:** 2026-12-13  **Closes:** G179  **Status:** Done

`urace-benchmarking/src/kpi_ingester.rs` — new `KpiIngester::ingest_from_sources(sources)` reads `kpi.json`, `coverage.json`, `benchmark_results.json` from each source root and GitHub Actions workflow run metrics; `LoopContext::new()` calls ingester and stores `kpi_dashboard: Arc<Mutex<KpiDashboard>>`; no manual wiring required beyond source attachment; test `kpi_ingestion` uses tempdir source with known kpi.json and asserts KpiDashboard populated.
