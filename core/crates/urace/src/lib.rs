//! Library surface for the `urace` crate — exposes CLI types and helpers for
//! integration tests that cannot link against the binary entry point.

pub mod bootstrap;
pub mod bypass_guard;
pub mod health_server;
pub mod metrics;
pub mod chain_units_audit;
pub mod dod_proof;
pub mod module_audit;
pub mod timestamp;
pub mod tunnel_audit;
pub mod verification_guard;
pub mod span_recorder;
pub mod telemetry;
pub mod source_adapter;
pub mod source_boundary;
pub mod circuit_breaker;
pub mod cli;
pub mod cli_exchange;
pub mod cli_governance;
pub mod cli_integration;
pub mod cli_metrics;
pub mod cli_network;
pub mod cli_product;
pub mod cli_reporting;
pub mod cli_runtime;
pub mod cli_settlement;
pub mod cli_setup;
pub mod cli_work;
pub mod config;
pub mod intent;
pub mod runtime_loop;
pub mod settlement_sink_adapter;
pub mod state;
pub mod version;

/// Format an operator-facing error with an actionable fix suggestion.
pub fn actionable_error(msg: &str, suggestion: &str) -> String {
    format!("[ERROR] {msg}\n  → Fix: {suggestion}")
}
