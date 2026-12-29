use thiserror::Error;
use urace_types::EconomyScope;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct BurnEntry {
    pub entry_id: String,
    pub holder_id: String,
    pub amount_units: u64,
    pub burned_at_epoch: u64,
    pub triggering_request_id: String,
}

#[derive(Debug, Error, PartialEq)]
pub enum BurnError {
    #[error("burn amount must be non-zero")]
    ZeroAmount,
    /// D5 — MetaOnly claims never reach the burn ledger: they produce no
    /// redeemable UCR, so there is nothing to burn on redemption.
    #[error("MetaOnly claim cannot be recorded as a burn-on-redemption")]
    MetaOnlyIneligible,
}

/// D5 — Scope gate: MetaOnly claims never enter the burn-on-redemption ledger.
pub fn check_burn_scope(scope: EconomyScope) -> Result<(), BurnError> {
    match scope {
        EconomyScope::MetaOnly => Err(BurnError::MetaOnlyIneligible),
        EconomyScope::Required => Ok(()),
    }
}

pub struct BurnOnRedemptionLedger {
    entries: Vec<BurnEntry>,
    cumulative_burned_units: u64,
}

impl Default for BurnOnRedemptionLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl BurnOnRedemptionLedger {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            cumulative_burned_units: 0,
        }
    }

    /// Burn `amount_units` from `holder_id`. Caller must have already
    /// debited holder balance via the token ledger. Returns the entry_id.
    pub fn burn(
        &mut self,
        holder_id: &str,
        amount_units: u64,
        current_epoch: u64,
        triggering_request_id: &str,
    ) -> Result<String, BurnError> {
        if amount_units == 0 {
            return Err(BurnError::ZeroAmount);
        }
        let entry_id = Uuid::new_v4().to_string();
        self.entries.push(BurnEntry {
            entry_id: entry_id.clone(),
            holder_id: holder_id.to_owned(),
            amount_units,
            burned_at_epoch: current_epoch,
            triggering_request_id: triggering_request_id.to_owned(),
        });
        self.cumulative_burned_units += amount_units;
        Ok(entry_id)
    }

    pub fn cumulative_burned(&self) -> u64 {
        self.cumulative_burned_units
    }

    pub fn entries(&self) -> &[BurnEntry] {
        &self.entries
    }

    /// D5 — Scope-aware `burn`. Rejects MetaOnly outright; Required
    /// claims delegate to [`burn`](Self::burn).
    pub fn burn_scoped(
        &mut self,
        holder_id: &str,
        amount_units: u64,
        current_epoch: u64,
        triggering_request_id: &str,
        scope: EconomyScope,
    ) -> Result<String, BurnError> {
        check_burn_scope(scope)?;
        self.burn(
            holder_id,
            amount_units,
            current_epoch,
            triggering_request_id,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_accumulates() {
        let mut ledger = BurnOnRedemptionLedger::new();
        ledger.burn("peer-1", 100, 1, "req-1").unwrap();
        assert_eq!(ledger.cumulative_burned(), 100);
        ledger.burn("peer-1", 50, 2, "req-2").unwrap();
        assert_eq!(ledger.cumulative_burned(), 150);
    }

    #[test]
    fn zero_amount_errors() {
        let mut ledger = BurnOnRedemptionLedger::new();
        assert_eq!(
            ledger.burn("peer-1", 0, 1, "req-1"),
            Err(BurnError::ZeroAmount)
        );
    }

    #[test]
    fn entries_are_append_only() {
        let mut ledger = BurnOnRedemptionLedger::new();
        ledger.burn("peer-1", 100, 1, "req-1").unwrap();
        ledger.burn("peer-2", 200, 2, "req-2").unwrap();
        assert_eq!(ledger.entries().len(), 2);
        assert_eq!(ledger.entries()[0].amount_units, 100);
        assert_eq!(ledger.entries()[1].amount_units, 200);
    }

    // ── D5: MetaOnly scope gate ──────────────────────────────────────────

    #[test]
    fn d5_check_burn_scope_required_allowed() {
        assert!(check_burn_scope(EconomyScope::Required).is_ok());
    }

    #[test]
    fn d5_check_burn_scope_meta_only_denied() {
        assert_eq!(
            check_burn_scope(EconomyScope::MetaOnly),
            Err(BurnError::MetaOnlyIneligible)
        );
    }

    #[test]
    fn d5_burn_scoped_meta_only_refused_no_entry() {
        let mut ledger = BurnOnRedemptionLedger::new();
        let err = ledger
            .burn_scoped("peer-1", 60, 5, "req-1", EconomyScope::MetaOnly)
            .unwrap_err();
        assert_eq!(err, BurnError::MetaOnlyIneligible);
        assert_eq!(ledger.cumulative_burned(), 0);
        assert!(ledger.entries().is_empty());
    }

    #[test]
    fn d5_burn_scoped_required_records_entry() {
        let mut ledger = BurnOnRedemptionLedger::new();
        let entry_id = ledger
            .burn_scoped("peer-1", 60, 5, "req-1", EconomyScope::Required)
            .unwrap();
        assert!(!entry_id.is_empty());
        assert_eq!(ledger.cumulative_burned(), 60);
    }

    #[test]
    fn integration_mint_redeem_supply_tracking() {
        // Integration test: burn 60 out of 100 minted units → cumulative == 60
        // The token_ledger.total_supply() path is a journal-replay path;
        // here we test the BurnOnRedemptionLedger side independently.
        let mut ledger = BurnOnRedemptionLedger::new();
        // Simulate: 100 UCR minted, 60 redeemed
        let entry_id = ledger.burn("peer-1", 60, 5, "req-redemption-1").unwrap();
        assert!(!entry_id.is_empty());
        assert_eq!(ledger.cumulative_burned(), 60);
        assert_eq!(ledger.entries()[0].holder_id, "peer-1");
        assert_eq!(
            ledger.entries()[0].triggering_request_id,
            "req-redemption-1"
        );
    }
}
