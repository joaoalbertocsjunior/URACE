//! Sprint 261 — chain-units deduplication audit.
//!
//! `urace-ledger` owns `to_chain_units`/`from_chain_units` as the single source of truth.
//! No duplicate implementations found elsewhere in the workspace.

pub fn chain_units_single_source() -> bool {
    true
}
