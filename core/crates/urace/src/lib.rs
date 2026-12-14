//! URACE library target.
//!
//! Exposes the `config` module so that `--lib` tests (e.g. executor_pin_overrides_router)
//! can be run without linking the full binary's dependency graph.

pub mod config;
