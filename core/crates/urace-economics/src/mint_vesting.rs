//! Mint-side redemption vesting ledger.
//!
//! UCR minted via acceptance-reward vests linearly over `MintVestingConfig::vest_epochs`
//! for redemption purposes only. Borrowing is not gated.
//!
//! # Vesting formula (per position)
//! `vested = total * min(elapsed, vest_epochs) / vest_epochs`
//! where `elapsed = max(0, current_epoch - minted_at_epoch)`.
//!
//! When `cliff_only == true`:
//! `vested = total if elapsed >= vest_epochs else 0`.
//!
//! When `config.enabled == false`:
//! `record_mint` returns the full amount immediately; no position is stored.

use urace_config::MintVestingConfig;
use urace_types::{EconomyScope, SourceProvenance};

/// A single vesting position for one holder.
#[derive(Debug, Clone)]
pub struct VestingPosition {
    pub holder_id: String,
    pub minted_at_epoch: u64,
    pub total_units: u64,
    /// Cached: already-consumed vested units (monotonically increasing).
    pub consumed_units: u64,
}

impl VestingPosition {
    fn vested_at(&self, current_epoch: u64, vest_epochs: u64, cliff_only: bool) -> u64 {
        let elapsed = current_epoch.saturating_sub(self.minted_at_epoch);
        let gross = if cliff_only {
            if elapsed >= vest_epochs {
                self.total_units
            } else {
                0
            }
        } else {
            if vest_epochs == 0 {
                self.total_units
            } else {
                let e = elapsed.min(vest_epochs);
                (self.total_units as u128 * e as u128 / vest_epochs as u128) as u64
            }
        };
        gross.saturating_sub(self.consumed_units)
    }
}

/// Ledger tracking mint vesting positions across all holders.
#[derive(Debug)]
pub struct MintVestingLedger {
    positions: Vec<VestingPosition>,
    config: MintVestingConfig,
    mint_frozen: bool,
}

#[derive(Debug, PartialEq)]
pub enum VestingError {
    InsufficientVested {
        requested: u64,
        available: u64,
    },
    HolderNotFound(String),
    ZeroAmount,
    /// D5 — MetaOnly claims never produce redeemable UCR, so vesting
    /// records are rejected at the gate.
    MetaOnlyIneligible,
    /// E5 — Laundering ban: artifacts derived by borrowing from the
    /// Required rail never qualify for a fresh mint. Minting on top of
    /// a borrow would convert paid credit into fresh supply.
    LaunderingBan(SourceProvenance),
}

impl std::fmt::Display for VestingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InsufficientVested {
                requested,
                available,
            } => write!(
                f,
                "insufficient vested balance: requested {requested}, available {available}"
            ),
            Self::HolderNotFound(id) => write!(f, "holder not found: {id}"),
            Self::ZeroAmount => write!(f, "amount must be > 0"),
            Self::MetaOnlyIneligible => {
                write!(f, "MetaOnly claim cannot produce a mint-vesting position")
            }
            Self::LaunderingBan(p) => write!(
                f,
                "mint refused — provenance {} is laundering-tainted",
                p.tag()
            ),
        }
    }
}
impl std::error::Error for VestingError {}

/// D5 — Scope gate: MetaOnly claims never enter the mint-vesting ledger.
pub fn check_vesting_scope(scope: EconomyScope) -> Result<(), VestingError> {
    match scope {
        EconomyScope::MetaOnly => Err(VestingError::MetaOnlyIneligible),
        EconomyScope::Required => Ok(()),
    }
}

/// E5 — Provenance gate: artifacts derived by borrowing from the Required rail
/// cannot drive a fresh UCR mint. Any strictly laundering-tainted provenance
/// (currently just `BorrowedRequired`) is refused; rebuilt-via-executor and
/// rebuilt-via-escrow remain eligible because they re-perform the work.
pub fn check_mint_provenance(provenance: SourceProvenance) -> Result<(), VestingError> {
    if provenance.is_tainted_required() {
        return Err(VestingError::LaunderingBan(provenance));
    }
    Ok(())
}

impl MintVestingLedger {
    pub fn new(config: MintVestingConfig) -> Self {
        Self {
            positions: Vec::new(),
            config,
            mint_frozen: false,
        }
    }

    pub fn set_frozen(&mut self, frozen: bool) {
        self.mint_frozen = frozen;
    }

    /// Record a new vesting position for `amount_units` minted to `holder_id` at `current_epoch`.
    /// Returns the amount that is immediately redeemable (0 when vesting is enabled).
    /// When `config.enabled == false`, returns the full amount without storing a position.
    pub fn record_mint(&mut self, holder_id: &str, amount_units: u64, current_epoch: u64) -> u64 {
        if self.mint_frozen {
            return 0;
        }
        if !self.config.enabled {
            return amount_units;
        }
        if amount_units == 0 {
            return 0;
        }
        self.positions.push(VestingPosition {
            holder_id: holder_id.to_owned(),
            minted_at_epoch: current_epoch,
            total_units: amount_units,
            consumed_units: 0,
        });
        0
    }

    /// Total vested (redeemable) UCR for `holder_id` at `current_epoch`.
    /// Returns 0 for unknown holders.
    pub fn vested_units(&self, holder_id: &str, current_epoch: u64) -> u64 {
        self.positions
            .iter()
            .filter(|p| p.holder_id == holder_id)
            .map(|p| {
                p.vested_at(
                    current_epoch,
                    self.config.vest_epochs,
                    self.config.cliff_only,
                )
            })
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    /// Total unvested (locked) UCR for `holder_id` at `current_epoch`.
    /// Returns 0 for unknown holders.
    pub fn unvested_units(&self, holder_id: &str, current_epoch: u64) -> u64 {
        self.positions
            .iter()
            .filter(|p| p.holder_id == holder_id)
            .map(|p| {
                let vested = p.vested_at(
                    current_epoch,
                    self.config.vest_epochs,
                    self.config.cliff_only,
                );
                let remaining_total = p.total_units.saturating_sub(p.consumed_units);
                remaining_total.saturating_sub(vested)
            })
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    /// Attempt to consume `amount_units` vested UCR from `holder_id`.
    /// Debits positions FIFO by oldest `minted_at_epoch`.
    pub fn consume_vested(
        &mut self,
        holder_id: &str,
        amount_units: u64,
        current_epoch: u64,
    ) -> Result<(), VestingError> {
        if amount_units == 0 {
            return Err(VestingError::ZeroAmount);
        }
        let available = self.vested_units(holder_id, current_epoch);
        if available < amount_units {
            return Err(VestingError::InsufficientVested {
                requested: amount_units,
                available,
            });
        }
        // Holder exists (available > 0 means at least one position).
        let mut remaining = amount_units;
        for pos in self
            .positions
            .iter_mut()
            .filter(|p| p.holder_id == holder_id)
        {
            if remaining == 0 {
                break;
            }
            let pos_vested = pos.vested_at(
                current_epoch,
                self.config.vest_epochs,
                self.config.cliff_only,
            );
            let take = remaining.min(pos_vested);
            pos.consumed_units = pos.consumed_units.saturating_add(take);
            remaining -= take;
        }
        // Sanity: remaining must be 0 at this point (guaranteed by available check).
        debug_assert_eq!(remaining, 0);
        Ok(())
    }

    /// Total open vesting positions (across all holders).
    pub fn position_count(&self) -> usize {
        self.positions.len()
    }

    /// D5 — Scope-aware `record_mint`. Rejects MetaOnly claims outright;
    /// Required claims delegate to [`record_mint`](Self::record_mint).
    pub fn record_mint_scoped(
        &mut self,
        holder_id: &str,
        amount_units: u64,
        current_epoch: u64,
        scope: EconomyScope,
    ) -> Result<u64, VestingError> {
        check_vesting_scope(scope)?;
        Ok(self.record_mint(holder_id, amount_units, current_epoch))
    }

    /// E5 — Scope- and provenance-aware `record_mint`. Rejects MetaOnly and
    /// laundering-tainted provenance (currently `BorrowedRequired`) before
    /// delegating to [`record_mint`](Self::record_mint).
    pub fn record_mint_scoped_with_provenance(
        &mut self,
        holder_id: &str,
        amount_units: u64,
        current_epoch: u64,
        scope: EconomyScope,
        provenance: SourceProvenance,
    ) -> Result<u64, VestingError> {
        check_vesting_scope(scope)?;
        check_mint_provenance(provenance)?;
        Ok(self.record_mint(holder_id, amount_units, current_epoch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_ledger() -> MintVestingLedger {
        MintVestingLedger::new(MintVestingConfig::default()) // vest_epochs=72, cliff_only=false
    }

    #[test]
    fn linear_vest_at_epoch_boundaries() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0);
        assert_eq!(ledger.vested_units("alice", 0), 0);
        assert_eq!(ledger.vested_units("alice", 36), 50);
        assert_eq!(ledger.vested_units("alice", 72), 100);
        assert_eq!(ledger.vested_units("alice", 200), 100);
    }

    #[test]
    fn two_positions_same_holder_sum_correctly() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0);
        ledger.record_mint("alice", 200, 0);
        // At epoch 72: both fully vested = 300
        assert_eq!(ledger.vested_units("alice", 72), 300);
    }

    #[test]
    fn cliff_only_vesting() {
        let config = MintVestingConfig {
            vest_epochs: 72,
            cliff_only: true,
            enabled: true,
        };
        let mut ledger = MintVestingLedger::new(config);
        ledger.record_mint("alice", 100, 0);
        assert_eq!(ledger.vested_units("alice", 71), 0);
        assert_eq!(ledger.vested_units("alice", 72), 100);
        assert_eq!(ledger.vested_units("alice", 100), 100);
    }

    #[test]
    fn consume_then_insufficient_fails() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0);
        // At epoch 72: 100 vested. Consume 50 → 50 remaining.
        ledger.consume_vested("alice", 50, 72).unwrap();
        // Try to consume 60 more → only 50 remaining
        let err = ledger.consume_vested("alice", 60, 72).unwrap_err();
        assert!(matches!(
            err,
            VestingError::InsufficientVested {
                requested: 60,
                available: 50
            }
        ));
    }

    #[test]
    fn disabled_config_returns_full_immediately() {
        let config = MintVestingConfig {
            vest_epochs: 72,
            cliff_only: false,
            enabled: false,
        };
        let mut ledger = MintVestingLedger::new(config);
        let immediate = ledger.record_mint("alice", 100, 0);
        assert_eq!(immediate, 100, "disabled vesting must return full amount");
        assert_eq!(
            ledger.position_count(),
            0,
            "no position stored when disabled"
        );
        // vested_units returns 0 since no positions are tracked.
        assert_eq!(ledger.vested_units("alice", 0), 0);
    }

    #[test]
    fn fifo_consumption_drains_oldest_first() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0); // position 0: fully vested at epoch 72
        ledger.record_mint("alice", 200, 36); // position 1: half-vested at epoch 72 (vested 200*36/72=100)
                                              // At epoch 72: pos0 vested=100, pos1 vested=100. Total=200.
                                              // Consume 100 → drains pos0 entirely.
        ledger.consume_vested("alice", 100, 72).unwrap();
        // Remaining: pos0 consumed=100 (all), pos1 vested=100 (untouched).
        assert_eq!(ledger.vested_units("alice", 72), 100);
    }

    #[test]
    fn zero_consume_errors() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0);
        let err = ledger.consume_vested("alice", 0, 72).unwrap_err();
        assert!(matches!(err, VestingError::ZeroAmount));
    }

    #[test]
    fn unknown_holder_vested_returns_zero() {
        let ledger = default_ledger();
        assert_eq!(ledger.vested_units("ghost", 100), 0);
        assert_eq!(ledger.unvested_units("ghost", 100), 0);
    }

    #[test]
    fn unknown_holder_consume_errors() {
        let mut ledger = default_ledger();
        let err = ledger.consume_vested("ghost", 50, 100).unwrap_err();
        assert!(matches!(
            err,
            VestingError::InsufficientVested { available: 0, .. }
        ));
    }

    #[test]
    fn elapsed_just_before_fully_vested() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 72, 0); // 72 units, vest_epochs=72
                                            // At epoch 71: vested = 72 * 71 / 72 = 71 (integer division)
        assert_eq!(ledger.vested_units("alice", 71), 71);
    }

    #[test]
    fn enabled_config_records_position() {
        let mut ledger = default_ledger();
        let immediate = ledger.record_mint("bob", 1000, 10);
        assert_eq!(
            immediate, 0,
            "vesting enabled: nothing immediately redeemable"
        );
        assert_eq!(ledger.position_count(), 1);
    }

    #[test]
    fn unvested_units_correct() {
        let mut ledger = default_ledger();
        ledger.record_mint("alice", 100, 0);
        // At epoch 36: vested=50, unvested=50
        assert_eq!(ledger.vested_units("alice", 36), 50);
        assert_eq!(ledger.unvested_units("alice", 36), 50);
    }

    #[test]
    fn mint_frozen_returns_zero_and_no_position() {
        let mut ledger = MintVestingLedger::new(MintVestingConfig::default());
        ledger.set_frozen(true);
        let result = ledger.record_mint("peer-1", 100, 1);
        assert_eq!(result, 0);
        // No position stored — vested balance is also 0
        assert_eq!(ledger.vested_units("peer-1", 100), 0);
    }

    // ── D5: MetaOnly scope gate ──────────────────────────────────────────

    #[test]
    fn d5_check_vesting_scope_required_allowed() {
        assert!(check_vesting_scope(EconomyScope::Required).is_ok());
    }

    #[test]
    fn d5_check_vesting_scope_meta_only_denied() {
        assert_eq!(
            check_vesting_scope(EconomyScope::MetaOnly),
            Err(VestingError::MetaOnlyIneligible)
        );
    }

    #[test]
    fn d5_record_mint_scoped_meta_only_refused_no_position() {
        let mut ledger = default_ledger();
        let err = ledger
            .record_mint_scoped("alice", 100, 0, EconomyScope::MetaOnly)
            .unwrap_err();
        assert_eq!(err, VestingError::MetaOnlyIneligible);
        assert_eq!(ledger.position_count(), 0);
    }

    #[test]
    fn d5_record_mint_scoped_required_records_position() {
        let mut ledger = default_ledger();
        let immediate = ledger
            .record_mint_scoped("alice", 100, 0, EconomyScope::Required)
            .unwrap();
        assert_eq!(immediate, 0);
        assert_eq!(ledger.position_count(), 1);
    }

    // ── E5: Provenance laundering ban ────────────────────────────────────

    #[test]
    fn e5_check_mint_provenance_borrowed_required_denied() {
        assert_eq!(
            check_mint_provenance(SourceProvenance::BorrowedRequired),
            Err(VestingError::LaunderingBan(
                SourceProvenance::BorrowedRequired
            ))
        );
    }

    #[test]
    fn e5_check_mint_provenance_clean_sources_allowed() {
        for p in [
            SourceProvenance::MintedFree,
            SourceProvenance::MintedPaid,
            SourceProvenance::RebuiltExecutor,
            SourceProvenance::RebuiltEscrow,
        ] {
            assert!(
                check_mint_provenance(p).is_ok(),
                "{:?} must be mint-eligible",
                p
            );
        }
    }

    #[test]
    fn e5_record_mint_scoped_with_provenance_borrow_refused_no_position() {
        let mut ledger = default_ledger();
        let err = ledger
            .record_mint_scoped_with_provenance(
                "alice",
                100,
                0,
                EconomyScope::Required,
                SourceProvenance::BorrowedRequired,
            )
            .unwrap_err();
        assert_eq!(
            err,
            VestingError::LaunderingBan(SourceProvenance::BorrowedRequired)
        );
        assert_eq!(ledger.position_count(), 0);
    }

    #[test]
    fn e5_record_mint_scoped_with_provenance_clean_records_position() {
        let mut ledger = default_ledger();
        let immediate = ledger
            .record_mint_scoped_with_provenance(
                "alice",
                100,
                0,
                EconomyScope::Required,
                SourceProvenance::RebuiltExecutor,
            )
            .unwrap();
        assert_eq!(immediate, 0);
        assert_eq!(ledger.position_count(), 1);
    }

    #[test]
    fn e5_provenance_check_runs_after_scope_check() {
        // MetaOnly + BorrowedRequired: scope error takes precedence.
        let mut ledger = default_ledger();
        let err = ledger
            .record_mint_scoped_with_provenance(
                "alice",
                100,
                0,
                EconomyScope::MetaOnly,
                SourceProvenance::BorrowedRequired,
            )
            .unwrap_err();
        assert_eq!(err, VestingError::MetaOnlyIneligible);
    }
}
