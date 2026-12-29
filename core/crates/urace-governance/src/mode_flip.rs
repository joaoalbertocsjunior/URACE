//! A10 — Mode-flip semantics + JoinBond.
//!
//! Opting **into** the paid rail (`off → on`) requires paying a bounded JoinBond.
//! Opting **out** (`on → off`) halts mint/settle but preserves redemption via the
//! existing `RedemptionQueue` invariant — this file never touches that path.
//!
//! # Carry semantics
//! - **Rep carry-over** is 1:1 at flip-in time; see [`rep_carry_amount`].
//! - **Old MetaOnly assets stay MetaOnly** — enforced by the `A3`/`A4` scope
//!   taint invariant, so this module does not retag any asset. It only records
//!   the user-level mode flip and the bond paid.
//!
//! # Off-to-on bond formula
//! `bond_usd = min(max_bond_usd, avg_monthly_required_borrow_volume_usd * avg_borrow_volume_fraction)`.

use std::collections::HashMap;
use thiserror::Error;
use urace_config::JoinBondConfig;

/// Direction of the mode flip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeFlipDirection {
    /// MetaOnly (opt-out) → Paid rail (opt-in). Requires JoinBond.
    OffToOn,
    /// Paid → MetaOnly. Freezes mint/settle for this user, keeps redemption.
    OnToOff,
}

/// Which capabilities are frozen after an `on → off` flip.
///
/// Redemption of UCR + pool shares remains available via `RedemptionQueue`;
/// everything else is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrozenRights {
    pub can_mint: bool,
    pub can_settle: bool,
    pub can_redeem: bool,
}

impl FrozenRights {
    pub const fn after_opt_out() -> Self {
        Self {
            can_mint: false,
            can_settle: false,
            can_redeem: true,
        }
    }
    pub const fn after_opt_in() -> Self {
        Self {
            can_mint: true,
            can_settle: true,
            can_redeem: true,
        }
    }
}

#[derive(Debug, Clone, Error, PartialEq)]
pub enum ModeFlipError {
    #[error("user '{0}' is already in the paid rail — no JoinBond needed")]
    AlreadyPaid(String),
    #[error("user '{0}' is already opted out")]
    AlreadyOptedOut(String),
    #[error(
        "insufficient bond paid: supplied {supplied_usd:.6} USD, required {required_usd:.6} USD"
    )]
    InsufficientBond {
        supplied_usd: f64,
        required_usd: f64,
    },
    #[error("invalid config: avg_borrow_volume_fraction out of [0, 1] range")]
    InvalidConfig,
}

/// Compute the required JoinBond for a user flipping off → on.
///
/// Returns `min(max_bond_usd, avg_monthly_required_borrow_usd * fraction)` (non-negative).
pub fn compute_join_bond(
    avg_monthly_required_borrow_usd: f64,
    cfg: &JoinBondConfig,
) -> Result<f64, ModeFlipError> {
    if !(0.0..=1.0).contains(&cfg.avg_borrow_volume_fraction) {
        return Err(ModeFlipError::InvalidConfig);
    }
    let volume_component =
        avg_monthly_required_borrow_usd.max(0.0) * cfg.avg_borrow_volume_fraction;
    Ok(volume_component.min(cfg.max_bond_usd))
}

/// 1:1 rep carry-over: a user flipping off → on transfers their accumulated
/// `rep_meta` as the starting `rep_required`. No discount, no multiplier.
pub fn rep_carry_amount(rep_meta_source: f64) -> f64 {
    rep_meta_source.max(0.0)
}

/// Mode-flip record. One per user; either direction overwrites the prior entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ModeFlipRecord {
    pub user_id: String,
    pub direction: ModeFlipDirection,
    pub epoch: u64,
    pub bond_paid_usd: f64,
    pub rights: FrozenRights,
}

/// Ledger tracking every user's current rail membership plus any bond they paid.
#[derive(Debug, Default)]
pub struct ModeFlipLedger {
    records: HashMap<String, ModeFlipRecord>,
}

impl ModeFlipLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Flip a user from MetaOnly → Paid (opt-in). Rejects if they are already paid.
    ///
    /// `bond_paid_usd` must be `>= compute_join_bond(avg_monthly_required_borrow_usd, cfg)`.
    pub fn flip_off_to_on(
        &mut self,
        user_id: &str,
        avg_monthly_required_borrow_usd: f64,
        bond_paid_usd: f64,
        epoch: u64,
        cfg: &JoinBondConfig,
    ) -> Result<&ModeFlipRecord, ModeFlipError> {
        if let Some(rec) = self.records.get(user_id) {
            if rec.direction == ModeFlipDirection::OffToOn {
                return Err(ModeFlipError::AlreadyPaid(user_id.to_owned()));
            }
        }
        let required = compute_join_bond(avg_monthly_required_borrow_usd, cfg)?;
        if bond_paid_usd < required {
            return Err(ModeFlipError::InsufficientBond {
                supplied_usd: bond_paid_usd,
                required_usd: required,
            });
        }
        let rec = ModeFlipRecord {
            user_id: user_id.to_owned(),
            direction: ModeFlipDirection::OffToOn,
            epoch,
            bond_paid_usd,
            rights: FrozenRights::after_opt_in(),
        };
        self.records.insert(user_id.to_owned(), rec);
        Ok(self.records.get(user_id).unwrap())
    }

    /// Flip a user from Paid → MetaOnly (opt-out). Mint/settle are frozen;
    /// redemption remains open through the existing RedemptionQueue path.
    pub fn flip_on_to_off(
        &mut self,
        user_id: &str,
        epoch: u64,
    ) -> Result<&ModeFlipRecord, ModeFlipError> {
        if let Some(rec) = self.records.get(user_id) {
            if rec.direction == ModeFlipDirection::OnToOff {
                return Err(ModeFlipError::AlreadyOptedOut(user_id.to_owned()));
            }
        }
        let rec = ModeFlipRecord {
            user_id: user_id.to_owned(),
            direction: ModeFlipDirection::OnToOff,
            epoch,
            bond_paid_usd: 0.0,
            rights: FrozenRights::after_opt_out(),
        };
        self.records.insert(user_id.to_owned(), rec);
        Ok(self.records.get(user_id).unwrap())
    }

    pub fn get(&self, user_id: &str) -> Option<&ModeFlipRecord> {
        self.records.get(user_id)
    }

    /// Current rights for `user_id`. Defaults to [`FrozenRights::after_opt_out`]
    /// when the user has never flipped (safer-default: assume opt-out).
    pub fn rights(&self, user_id: &str) -> FrozenRights {
        self.records
            .get(user_id)
            .map(|r| r.rights)
            .unwrap_or_else(FrozenRights::after_opt_out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> JoinBondConfig {
        JoinBondConfig::default()
    }

    #[test]
    fn a10_bond_capped_by_max_usd() {
        // avg × fraction = 100 × 0.5 = 50, capped at 10.
        let bond = compute_join_bond(100.0, &cfg()).unwrap();
        assert!((bond - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a10_bond_floor_from_small_volume() {
        // avg × fraction = 4 × 0.5 = 2, well below cap.
        let bond = compute_join_bond(4.0, &cfg()).unwrap();
        assert!((bond - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a10_bond_negative_volume_clamped_to_zero() {
        let bond = compute_join_bond(-5.0, &cfg()).unwrap();
        assert_eq!(bond, 0.0);
    }

    #[test]
    fn a10_bond_rejects_out_of_range_fraction() {
        let bad = JoinBondConfig {
            max_bond_usd: 10.0,
            avg_borrow_volume_fraction: 1.5,
        };
        assert_eq!(
            compute_join_bond(10.0, &bad),
            Err(ModeFlipError::InvalidConfig)
        );
    }

    #[test]
    fn a10_rep_carry_is_one_to_one() {
        assert_eq!(rep_carry_amount(42.0), 42.0);
        assert_eq!(rep_carry_amount(0.0), 0.0);
        assert_eq!(rep_carry_amount(-3.0), 0.0);
    }

    #[test]
    fn a10_off_to_on_requires_bond() {
        let mut led = ModeFlipLedger::new();
        let err = led
            .flip_off_to_on("alice", 100.0, 1.0, 0, &cfg())
            .unwrap_err();
        assert!(matches!(err, ModeFlipError::InsufficientBond { .. }));
    }

    #[test]
    fn a10_off_to_on_succeeds_at_or_above_bond() {
        let mut led = ModeFlipLedger::new();
        let rec = led.flip_off_to_on("bob", 100.0, 10.0, 7, &cfg()).unwrap();
        assert_eq!(rec.direction, ModeFlipDirection::OffToOn);
        assert_eq!(rec.rights, FrozenRights::after_opt_in());
        assert_eq!(rec.epoch, 7);
    }

    #[test]
    fn a10_on_to_off_freezes_mint_settle_keeps_redeem() {
        let mut led = ModeFlipLedger::new();
        led.flip_off_to_on("c", 1.0, 1.0, 0, &cfg()).unwrap();
        let rec = led.flip_on_to_off("c", 8).unwrap();
        assert_eq!(rec.direction, ModeFlipDirection::OnToOff);
        assert!(!rec.rights.can_mint);
        assert!(!rec.rights.can_settle);
        assert!(
            rec.rights.can_redeem,
            "redemption must remain open after opt-out"
        );
    }

    #[test]
    fn a10_default_rights_are_opt_out_safe_default() {
        let led = ModeFlipLedger::new();
        let r = led.rights("never-seen");
        assert_eq!(r, FrozenRights::after_opt_out());
    }

    #[test]
    fn a10_cannot_flip_off_to_on_twice() {
        let mut led = ModeFlipLedger::new();
        led.flip_off_to_on("d", 0.0, 0.0, 0, &cfg()).unwrap();
        let err = led.flip_off_to_on("d", 0.0, 0.0, 1, &cfg()).unwrap_err();
        assert!(matches!(err, ModeFlipError::AlreadyPaid(ref s) if s == "d"));
    }
}
