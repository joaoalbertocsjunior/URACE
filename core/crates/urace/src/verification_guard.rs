//! Verification guard — prevents disabled verification from silently passing in production.
//!
//! When URACE_SKIP_VERIFICATION=1 is set, all verification calls are skipped.
//! This module makes skipping explicit and auditable.

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum VerificationMode {
    Required,
    Skipped,
}

pub struct VerificationGuard;

impl VerificationGuard {
    /// Returns the current verification mode from env.
    pub fn mode() -> VerificationMode {
        if std::env::var("URACE_SKIP_VERIFICATION").as_deref() == Ok("1") {
            VerificationMode::Skipped
        } else {
            VerificationMode::Required
        }
    }

    /// Returns true when verification must run.
    pub fn is_required() -> bool {
        Self::mode() == VerificationMode::Required
    }
}

/// Returns true if a crash-recovery in-flight checkpoint exists at the standard path.
pub fn has_in_flight_checkpoint(state_dir: &Path) -> bool {
    state_dir.join("cycle_in_flight.json").exists()
}

/// Clears the crash-recovery checkpoint if present.
pub fn clear_checkpoint(state_dir: &Path) -> std::io::Result<()> {
    let path = state_dir.join("cycle_in_flight.json");
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
