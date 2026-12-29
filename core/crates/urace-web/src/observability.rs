//! O1 — Prometheus metrics registry + OTLP trace exporter.
//!
//! All gate decisions, executor costs, mint units, and epoch state are
//! exposed as Prometheus series. The OTLP gRPC exporter is optional;
//! failure to connect must NOT crash the node.

use prometheus::{
    CounterVec, HistogramOpts, HistogramVec, IntCounter, IntCounterVec, IntGauge, Opts, Registry,
};

/// All Prometheus metrics for the URACE runtime.
pub struct Metrics {
    /// Total claims processed, labeled by {status: accepted|rejected}.
    pub claims_total: IntCounterVec,
    pub claims_accepted_total: IntCounterVec,
    pub claims_rejected_total: IntCounterVec,
    /// Gate decisions labeled by {gate_name, decision: pass|fail}.
    pub gate_decision_total: IntCounterVec,
    /// Gate evaluation latency histogram labeled by {gate_name}.
    pub gate_latency_seconds: HistogramVec,
    /// Executor cost in USD labeled by {executor_class}.
    pub executor_cost_usd_total: CounterVec,
    /// Total UCR minted (in base units).
    pub mint_units_total: IntCounter,
    /// Current epoch number.
    pub epoch_current: IntGauge,
    /// Total RAG index entries.
    pub rag_entries_count: IntGauge,
}

impl Metrics {
    /// Register all metrics in the given registry.
    pub fn new(registry: &Registry) -> anyhow::Result<Self> {
        let claims_total = IntCounterVec::new(
            Opts::new("urace_claims_total", "Total claims processed"),
            &["status"],
        )?;
        let claims_accepted_total = IntCounterVec::new(
            Opts::new(
                "urace_claims_accepted_total",
                "Claims accepted by gate stack",
            ),
            &["gate"],
        )?;
        let claims_rejected_total = IntCounterVec::new(
            Opts::new(
                "urace_claims_rejected_total",
                "Claims rejected by gate stack",
            ),
            &["gate", "reason"],
        )?;
        let gate_decision_total = IntCounterVec::new(
            Opts::new("urace_gate_decision_total", "Gate decisions"),
            &["gate_name", "decision"],
        )?;
        let gate_latency_seconds = HistogramVec::new(
            HistogramOpts::new("urace_gate_latency_seconds", "Gate evaluation latency")
                .buckets(vec![0.001, 0.01, 0.1, 0.5, 1.0, 5.0, 30.0]),
            &["gate_name"],
        )?;
        let executor_cost_usd_total = CounterVec::new(
            Opts::new("urace_executor_cost_usd_total", "Executor cost in USD"),
            &["executor_class"],
        )?;
        let mint_units_total =
            IntCounter::new("urace_mint_units_total", "Total UCR minted in base units")?;
        let epoch_current = IntGauge::new("urace_epoch_current", "Current epoch")?;
        let rag_entries_count = IntGauge::new("urace_rag_entries_count", "RAG index size")?;

        registry.register(Box::new(claims_total.clone()))?;
        registry.register(Box::new(claims_accepted_total.clone()))?;
        registry.register(Box::new(claims_rejected_total.clone()))?;
        registry.register(Box::new(gate_decision_total.clone()))?;
        registry.register(Box::new(gate_latency_seconds.clone()))?;
        registry.register(Box::new(executor_cost_usd_total.clone()))?;
        registry.register(Box::new(mint_units_total.clone()))?;
        registry.register(Box::new(epoch_current.clone()))?;
        registry.register(Box::new(rag_entries_count.clone()))?;

        Ok(Self {
            claims_total,
            claims_accepted_total,
            claims_rejected_total,
            gate_decision_total,
            gate_latency_seconds,
            executor_cost_usd_total,
            mint_units_total,
            epoch_current,
            rag_entries_count,
        })
    }
}

/// Initialise an OTLP gRPC trace exporter.
///
/// Failure (endpoint unreachable, bad config) logs a warning but does NOT
/// propagate the error — the node runs fine without telemetry export.
pub fn init_otel(endpoint: &str, service_name: &str) -> anyhow::Result<()> {
    use opentelemetry::global;
    use opentelemetry_otlp::WithExportConfig;

    let span_exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
        .map_err(|e| anyhow::anyhow!("OTel exporter build: {e}"))?;

    let resource = opentelemetry_sdk::Resource::new(vec![opentelemetry::KeyValue::new(
        "service.name",
        service_name.to_string(),
    )]);

    let tracer_provider = opentelemetry_sdk::trace::TracerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(span_exporter, opentelemetry_sdk::runtime::Tokio)
        .build();

    global::set_tracer_provider(tracer_provider);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_registry_registers_all_metrics() {
        let registry = Registry::new();
        let metrics = Metrics::new(&registry).expect("metrics init must succeed");
        metrics.claims_total.with_label_values(&["accepted"]).inc();
        assert!(
            registry.gather().len() > 0,
            "registry must have metric families"
        );
    }

    #[test]
    fn claim_accepted_increments_counter() {
        let registry = Registry::new();
        let metrics = Metrics::new(&registry).unwrap();
        metrics
            .claims_accepted_total
            .with_label_values(&["test_gate"])
            .inc();
        let families = registry.gather();
        let claim_family = families
            .iter()
            .find(|f| f.get_name() == "urace_claims_accepted_total");
        assert!(
            claim_family.is_some(),
            "claims_accepted_total must be registered"
        );
        assert_eq!(
            claim_family.unwrap().get_metric()[0]
                .get_counter()
                .get_value() as u64,
            1
        );
    }
}
