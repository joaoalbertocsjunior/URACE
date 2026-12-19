//! Core runtime loop library for URACE.
//!
//! Extracted from the `urace` binary crate to enable integration testing without
//! spawning a full process.  The `urace` binary depends on this crate and re-exports
//! its public surface via `pub use urace_runtime::...`.

pub mod circuit_breaker;
pub mod config;
pub mod health_server;
pub mod intent;
pub mod metrics;
pub mod runtime_loop;
pub mod state;
