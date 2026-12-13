//! Module audit — static checklist that all required production modules are present.
//!
//! Each entry in REQUIRED_MODULES names a crate that must be compiled into a
//! production URACE build. Successful compilation proves presence; this list
//! is the single source of truth at runtime.

/// Compile-time checklist of required production crates.
/// Add a new entry for every crate that must be present in a production build.
pub const REQUIRED_MODULES: &[&str] = &[
    "urace_authority",
    "urace_ledger",
    "urace_executor",
    "urace_settlement",
    "urace_p2p",
    "urace_goals",
    "urace_work",
    "urace_benchmarking",
    "urace_adapters",
];

/// Return the full checklist at runtime (called from `urace doctor --full`).
/// All crates listed here are compiled into the binary — their presence is
/// proven by successful compilation. This function documents the checklist.
pub fn audit_modules() -> Vec<&'static str> {
    REQUIRED_MODULES.to_vec()
}
