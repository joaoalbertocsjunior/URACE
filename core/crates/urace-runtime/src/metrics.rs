//! 21-E: Prometheus metrics for the URACE runtime.
//!
//! Global metrics are registered once via `lazy_static!`. Use the exported
//! statics directly from any module in this crate.
//!
//! Instrumentation sites:
//! - `runtime_loop`: `ACTIVE_PEERS`, `CYCLE_NUMBER` updated each cycle.
//! - `urace-goals` mint gate: `MINT_ATTEMPTS` incremented via runtime_loop wrapper.
//! - Wash-trade detection: `WASH_TRADE_DETECTIONS` incremented on detection.
//! - Settlement: `SETTLEMENT_ATTEMPTS` and `SETTLEMENT_LATENCY_MS` via runtime_loop wrapper.

use lazy_static::lazy_static;
use prometheus::{
    Counter, CounterVec, Encoder, Gauge, Histogram, HistogramOpts, Opts, Registry, TextEncoder,
};

lazy_static! {
    /// Global Prometheus registry.
    pub static ref REGISTRY: Registry = Registry::new();

    /// authority_resolved_total{outcome="authorized|denied|requires_decision"}
    pub static ref AUTHORITY_RESOLVED: CounterVec = {
        let opts = Opts::new("authority_resolved_total", "Number of authority resolve() calls by outcome");
        let cv = CounterVec::new(opts, &["outcome"]).expect("authority_resolved_total registration");
        REGISTRY.register(Box::new(cv.clone())).expect("register authority_resolved_total");
        cv
    };

    /// mint_attempts_total{result="minted|suppressed|zero_delta"}
    pub static ref MINT_ATTEMPTS: CounterVec = {
        let opts = Opts::new("mint_attempts_total", "Number of mint gate evaluations by result");
        let cv = CounterVec::new(opts, &["result"]).expect("mint_attempts_total registration");
        REGISTRY.register(Box::new(cv.clone())).expect("register mint_attempts_total");
        cv
    };

    /// wash_trade_detections_total
    pub static ref WASH_TRADE_DETECTIONS: Counter = {
        let opts = Opts::new("wash_trade_detections_total", "Number of wash-trade detections");
        let c = Counter::with_opts(opts).expect("wash_trade_detections_total registration");
        REGISTRY.register(Box::new(c.clone())).expect("register wash_trade_detections_total");
        c
    };

    /// settlement_attempts_total{rail="lightning|evm|none",result="settled|failed|pending|error"}
    pub static ref SETTLEMENT_ATTEMPTS: CounterVec = {
        let opts = Opts::new("settlement_attempts_total", "Number of settlement attempts by rail and result");
        let cv = CounterVec::new(opts, &["rail", "result"]).expect("settlement_attempts_total registration");
        REGISTRY.register(Box::new(cv.clone())).expect("register settlement_attempts_total");
        cv
    };

    /// active_peers (gauge)
    pub static ref ACTIVE_PEERS: Gauge = {
        let opts = Opts::new("active_peers", "Current number of P2P peers in the routing table");
        let g = Gauge::with_opts(opts).expect("active_peers registration");
        REGISTRY.register(Box::new(g.clone())).expect("register active_peers");
        g
    };

    /// ledger_block_count (gauge)
    pub static ref LEDGER_BLOCK_COUNT: Gauge = {
        let opts = Opts::new("ledger_block_count", "Number of entries in the HMAC-chained ledger");
        let g = Gauge::with_opts(opts).expect("ledger_block_count registration");
        REGISTRY.register(Box::new(g.clone())).expect("register ledger_block_count");
        g
    };

    /// cycle_number (gauge)
    pub static ref CYCLE_NUMBER: Gauge = {
        let opts = Opts::new("cycle_number", "Current runtime loop cycle number");
        let g = Gauge::with_opts(opts).expect("cycle_number registration");
        REGISTRY.register(Box::new(g.clone())).expect("register cycle_number");
        g
    };

    /// authority_latency_ms (histogram): buckets 0.1, 0.5, 1, 5, 10 ms
    pub static ref AUTHORITY_LATENCY_MS: Histogram = {
        let opts = HistogramOpts::new(
            "authority_latency_ms",
            "Latency of authority resolve() calls in milliseconds",
        )
        .buckets(vec![0.1, 0.5, 1.0, 5.0, 10.0]);
        let h = Histogram::with_opts(opts).expect("authority_latency_ms registration");
        REGISTRY.register(Box::new(h.clone())).expect("register authority_latency_ms");
        h
    };

    /// settlement_latency_ms (histogram): buckets 10, 50, 100, 500, 1000, 5000 ms
    pub static ref SETTLEMENT_LATENCY_MS: Histogram = {
        let opts = HistogramOpts::new(
            "settlement_latency_ms",
            "Latency of settlement rail calls in milliseconds",
        )
        .buckets(vec![10.0, 50.0, 100.0, 500.0, 1000.0, 5000.0]);
        let h = Histogram::with_opts(opts).expect("settlement_latency_ms registration");
        REGISTRY.register(Box::new(h.clone())).expect("register settlement_latency_ms");
        h
    };
}

/// Render all registered metrics to Prometheus text format.
pub fn gather_metrics() -> String {
    // Force lazy initialization of all statics before gathering.
    let _ = &*AUTHORITY_RESOLVED;
    let _ = &*MINT_ATTEMPTS;
    let _ = &*WASH_TRADE_DETECTIONS;
    let _ = &*SETTLEMENT_ATTEMPTS;
    let _ = &*ACTIVE_PEERS;
    let _ = &*LEDGER_BLOCK_COUNT;
    let _ = &*CYCLE_NUMBER;
    let _ = &*AUTHORITY_LATENCY_MS;
    let _ = &*SETTLEMENT_LATENCY_MS;

    let encoder = TextEncoder::new();
    let metric_families = REGISTRY.gather();
    let mut buf = Vec::new();
    if let Err(e) = encoder.encode(&metric_families, &mut buf) {
        tracing::warn!(error = %e, "metrics: encode error");
        return String::new();
    }
    String::from_utf8(buf).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gather_metrics_returns_non_empty_string_with_authority_resolved() {
        // Force registration by touching each static.
        AUTHORITY_RESOLVED.with_label_values(&["authorized"]).inc();
        let output = gather_metrics();
        assert!(
            !output.is_empty(),
            "gather_metrics must return non-empty string"
        );
        assert!(
            output.contains("authority_resolved_total"),
            "output must contain 'authority_resolved_total', got:\n{output}"
        );
    }

    #[test]
    fn all_metrics_registered() {
        // Verify all expected metric names appear.
        MINT_ATTEMPTS.with_label_values(&["minted"]).inc();
        WASH_TRADE_DETECTIONS.inc();
        SETTLEMENT_ATTEMPTS
            .with_label_values(&["lightning", "settled"])
            .inc();
        ACTIVE_PEERS.set(3.0);
        LEDGER_BLOCK_COUNT.set(100.0);
        CYCLE_NUMBER.set(42.0);
        AUTHORITY_LATENCY_MS.observe(1.5);
        SETTLEMENT_LATENCY_MS.observe(50.0);

        let output = gather_metrics();
        for name in &[
            "mint_attempts_total",
            "wash_trade_detections_total",
            "settlement_attempts_total",
            "active_peers",
            "ledger_block_count",
            "cycle_number",
            "authority_latency_ms",
            "settlement_latency_ms",
        ] {
            assert!(
                output.contains(name),
                "metrics output missing '{name}':\n{output}"
            );
        }
    }
}
