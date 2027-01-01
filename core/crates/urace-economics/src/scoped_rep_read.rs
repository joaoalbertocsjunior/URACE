//! F3 — Scope-pin every UCR-adjacent rep read.
//!
//! Any read of consumption reputation that feeds a UCR-earning path
//! (borrow pricing, mint eligibility, royalty distribution, …) must
//! commit to a single scope at the point the read is constructed.
//! [`ScopePinnedRepReader`] is the compile-time pin: the scope is baked
//! into the handle, and the read method takes only `user_id` — there is
//! no dynamic scope argument that a caller could get wrong by accident.
//!
//! The pin is the contract. F4 (bidirectional isolation) layers on top:
//! every UCR-adjacent call site constructs a pinned reader with the
//! scope of the flow it lives in, and never reaches past it.

use urace_types::EconomyScope;

use crate::consumption_rep::ConsumptionRepLedger;

/// Handle that reads only one rail's rep. Construct with
/// [`ScopePinnedRepReader::for_scope`] and reuse across calls inside
/// the same scope flow.
#[derive(Debug)]
pub struct ScopePinnedRepReader<'a> {
    ledger: &'a ConsumptionRepLedger,
    scope: EconomyScope,
}

impl<'a> ScopePinnedRepReader<'a> {
    pub fn for_scope(ledger: &'a ConsumptionRepLedger, scope: EconomyScope) -> Self {
        Self { ledger, scope }
    }

    /// Convenience constructor for the free rail.
    pub fn for_meta(ledger: &'a ConsumptionRepLedger) -> Self {
        Self::for_scope(ledger, EconomyScope::MetaOnly)
    }

    /// Convenience constructor for the paid rail.
    pub fn for_required(ledger: &'a ConsumptionRepLedger) -> Self {
        Self::for_scope(ledger, EconomyScope::Required)
    }

    /// Scope this reader was pinned to.
    pub fn scope(&self) -> EconomyScope {
        self.scope
    }

    /// Rep for `user_id` inside the pinned scope. No cross-scope fallback.
    pub fn rep(&self, user_id: &str) -> f64 {
        self.ledger.rep_for(user_id, self.scope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f3_pinned_reader_reads_only_its_scope() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f-m", EconomyScope::MetaOnly)
            .unwrap();
        l.record_consumption("alice", "f-r", EconomyScope::Required)
            .unwrap();
        let meta = ScopePinnedRepReader::for_meta(&l);
        let req = ScopePinnedRepReader::for_required(&l);
        assert!((meta.rep("alice") - 1.0).abs() < 1e-9);
        assert!((req.rep("alice") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn f3_pinned_reader_does_not_leak_across_scopes() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::MetaOnly)
            .unwrap();
        let req = ScopePinnedRepReader::for_required(&l);
        assert_eq!(req.rep("alice"), 0.0);
    }

    #[test]
    fn f3_unknown_user_reads_zero() {
        let l = ConsumptionRepLedger::new();
        let r = ScopePinnedRepReader::for_required(&l);
        assert_eq!(r.rep("ghost"), 0.0);
    }

    #[test]
    fn f3_scope_is_queryable() {
        let l = ConsumptionRepLedger::new();
        assert_eq!(
            ScopePinnedRepReader::for_meta(&l).scope(),
            EconomyScope::MetaOnly
        );
        assert_eq!(
            ScopePinnedRepReader::for_required(&l).scope(),
            EconomyScope::Required
        );
    }

    #[test]
    fn f3_generic_for_scope_constructor_works() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        let r = ScopePinnedRepReader::for_scope(&l, EconomyScope::Required);
        assert!((r.rep("alice") - 1.0).abs() < 1e-9);
    }
}
