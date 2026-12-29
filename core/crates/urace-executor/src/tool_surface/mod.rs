//! A10 — Sanctioned tool surface for executors.
//!
//! Exposes debugger, profiler, browser, and DB inspector as authority-gated
//! tools that run inside a `WorktreeSandbox` and are bounded by `RuntimeBudget`.
//!
//! # Invariants
//! - Every tool invocation requires `AuthorizationDecision::Allow`.
//! - Tools run inside the caller-supplied `WorktreeSandbox` root.
//! - Budget caps (A3) are applied by the caller wrapping `invoke()` in
//!   `RuntimeBudget::guard()`.
//! - Parent environment is NEVER forwarded to tool processes.

pub mod browser;
pub mod db_inspector;
pub mod debugger;
pub mod profiler;

pub use browser::{BrowserError, BrowserOutput, BrowserTool};
pub use db_inspector::{DbInspectorError, DbInspectorOutput, DbInspectorTool};
pub use debugger::{DebuggerError, DebuggerOutput, DebuggerTool};
pub use profiler::{ProfilerError, ProfilerOutput, ProfilerTool};

use urace_authority::AuthorizationDecision;

/// Tool kind used in authority scope checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolKind {
    Debugger,
    Profiler,
    Browser,
    DbInspector,
}

/// Return `Err` if the decision is not `Allow`.
/// Tools must call this before invoking any subprocess.
pub fn require_allow(decision: &AuthorizationDecision, tool: ToolKind) -> Result<(), String> {
    if decision.is_allow() {
        Ok(())
    } else {
        Err(format!(
            "tool {:?} denied: authority decision is not Allow",
            tool
        ))
    }
}

/// Capability tag added to `capabilities.rs` SKILL_VOCABULARY (informational).
pub const CAP_DEBUG: &str = "debug";
pub const CAP_PROFILE: &str = "profile";
pub const CAP_BROWSE: &str = "browse";
pub const CAP_DB_INSPECT: &str = "db_inspect";
