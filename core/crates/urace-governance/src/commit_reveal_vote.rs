//! Commit-reveal voting helpers — re-exported from `urace-schema`.
//!
//! The canonical implementation lives in `urace_schema::commit_reveal_vote`
//! to avoid a circular crate dependency (`urace-governance` → `urace-schema`).
//! This module re-exports the public surface so callers that import from
//! `urace-governance` get a stable path.

pub use urace_schema::commit_reveal_vote::{commit_vote, reveal_vote};
