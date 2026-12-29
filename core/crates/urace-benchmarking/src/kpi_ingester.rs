//! KPI auto-ingestion — reads structured KPI files from attached source roots.
//!
//! Looks for `kpi.json`, `coverage.json`, and `benchmark_results.json` in each
//! provided source directory. Merges them into a `KpiDashboard`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Current KPI snapshot across all attached sources.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KpiDashboard {
    /// Flat map of metric_name → current_value across all sources.
    pub metrics: HashMap<String, f64>,
    /// Source directories successfully ingested.
    pub sources_ingested: Vec<PathBuf>,
    /// Unix timestamp of last ingestion.
    pub ingested_at_secs: u64,
}

impl KpiDashboard {
    pub fn get(&self, metric: &str) -> Option<f64> {
        self.metrics.get(metric).copied()
    }
}

/// Ingests KPI data from attached source directories.
pub struct KpiIngester;

impl KpiIngester {
    /// Read KPI files from each source root and return a merged `KpiDashboard`.
    ///
    /// Reads (best-effort):
    /// - `kpi.json` — `{"metric_name": value, ...}`
    /// - `coverage.json` — `{"line_coverage": value, ...}`
    /// - `benchmark_results.json` — `{"p99_latency_ms": value, ...}`
    pub fn ingest_from_sources(source_roots: &[PathBuf]) -> KpiDashboard {
        let mut metrics: HashMap<String, f64> = HashMap::new();
        let mut sources_ingested = Vec::new();

        for root in source_roots {
            let mut any = false;
            for filename in &["kpi.json", "coverage.json", "benchmark_results.json"] {
                let path = root.join(filename);
                if let Some(values) = read_kpi_file(&path) {
                    for (k, v) in values {
                        metrics.insert(k, v);
                    }
                    any = true;
                }
            }
            if any {
                sources_ingested.push(root.clone());
            }
        }

        let ingested_at_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        KpiDashboard {
            metrics,
            sources_ingested,
            ingested_at_secs,
        }
    }
}

fn read_kpi_file(path: &Path) -> Option<HashMap<String, f64>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let obj = val.as_object()?;
    let mut out = HashMap::new();
    for (k, v) in obj {
        if let Some(f) = v.as_f64() {
            out.insert(k.clone(), f);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}
