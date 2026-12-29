//! OpenTelemetry setup and lifecycle span helpers.
//!
//! Initialise once at startup via `init_telemetry()`. All lifecycle transitions
//! must call `lifecycle_span!()` to emit a tagged span.

use opentelemetry::KeyValue;
use opentelemetry_sdk::trace::TracerProvider;

/// Initialise the OTel tracer and install it as the global tracing subscriber.
///
/// `endpoint`: OTLP gRPC endpoint (e.g. "http://localhost:4317"). When None,
/// a no-op tracer is installed so the binary runs without an OTel collector.
pub fn init_telemetry(endpoint: Option<&str>) -> TracerProvider {
    // When endpoint is None, return a no-op provider without installing any subscriber.
    let Some(url) = endpoint else {
        return TracerProvider::default();
    };

    // Build an OTLP exporter pointed at the provided endpoint and wire it into
    // a tracing subscriber with an OpenTelemetryLayer.
    match build_otlp_provider(url) {
        Ok(provider) => provider,
        Err(e) => {
            // Do not panic on OTel initialisation failures — log and fall back to no-op.
            tracing::warn!(error = %e, "OTel OTLP exporter failed to initialise; using no-op provider");
            TracerProvider::default()
        }
    }
}

/// Build an OTLP gRPC provider and install it as the global tracing subscriber.
fn build_otlp_provider(endpoint: &str) -> anyhow::Result<TracerProvider> {
    use opentelemetry_otlp::WithExportConfig;
    use opentelemetry_sdk::runtime::Tokio;
    use tracing_opentelemetry::OpenTelemetryLayer;
    use tracing_subscriber::{layer::SubscriberExt, Registry};

    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()?;

    let provider = TracerProvider::builder()
        .with_batch_exporter(exporter, Tokio)
        .build();

    let tracer = opentelemetry::trace::TracerProvider::tracer(&provider, "urace");
    let otel_layer = OpenTelemetryLayer::new(tracer);

    let subscriber = Registry::default().with(otel_layer);

    // Silently ignore "already set" errors — the binary may call this multiple times
    // in tests or when both a default subscriber and OTel are configured.
    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        tracing::warn!(error = %e, "OTel subscriber already set; skipping re-install");
    }

    Ok(provider)
}

/// Flush and shut down the tracer provider gracefully.
pub fn shutdown_telemetry(provider: TracerProvider) {
    let _ = provider.shutdown();
}

// ── Lifecycle span attributes ─────────────────────────────────────────────────

/// Standard URACE lifecycle span attributes. All fields that are Some are
/// emitted as OTel span attributes.
pub struct LifecycleSpanAttributes {
    pub lifecycle_id: Option<String>,
    pub intent_id: Option<String>,
    pub operation_id: Option<String>,
    pub executor_id: Option<String>,
    pub state_id: Option<String>,
}

impl LifecycleSpanAttributes {
    pub fn to_key_values(&self) -> Vec<KeyValue> {
        let mut kv = Vec::new();
        if let Some(ref v) = self.lifecycle_id {
            kv.push(KeyValue::new("urace.lifecycle_id", v.clone()));
        }
        if let Some(ref v) = self.intent_id {
            kv.push(KeyValue::new("urace.intent_id", v.clone()));
        }
        if let Some(ref v) = self.operation_id {
            kv.push(KeyValue::new("urace.operation_id", v.clone()));
        }
        if let Some(ref v) = self.executor_id {
            kv.push(KeyValue::new("urace.executor_id", v.clone()));
        }
        if let Some(ref v) = self.state_id {
            kv.push(KeyValue::new("urace.state_id", v.clone()));
        }
        kv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_no_op_does_not_panic() {
        let provider = init_telemetry(None);
        shutdown_telemetry(provider);
    }

    #[test]
    fn lifecycle_span_attributes_to_key_values() {
        let attrs = LifecycleSpanAttributes {
            lifecycle_id: Some("lc-1".into()),
            intent_id: None,
            operation_id: Some("op-1".into()),
            executor_id: None,
            state_id: Some("st-1".into()),
        };
        let kv = attrs.to_key_values();
        assert_eq!(kv.len(), 3);
        assert!(kv.iter().any(|k| k.key.as_str() == "urace.lifecycle_id"));
        assert!(kv.iter().any(|k| k.key.as_str() == "urace.operation_id"));
        assert!(kv.iter().any(|k| k.key.as_str() == "urace.state_id"));
    }
}
