//! Contribution claim state machine — submit → verify → attribute.
//!
//! Types are defined in `duties` (separation-of-duties enforcement lives
//! alongside the state machine). This module re-exports them under the
//! `contribution` namespace for the ECO-SPEC-3 public API surface.

pub use crate::duties::{ClaimStatus, ContributionClaim, ContributionError};
