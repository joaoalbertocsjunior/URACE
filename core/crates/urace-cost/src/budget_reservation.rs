//! Budget reservation — pre-dispatch cost ceiling with exact-decimal accounting.
//!
//! A `BudgetReservation` is created before work is dispatched to an executor.
//! When the executor returns, `reconcile()` closes the reservation and flags any
//! overrun. All cost comparisons use `Decimal` — never `f64`.

use std::collections::HashMap;

use parking_lot::Mutex;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

// ── Types ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetReservation {
    pub reservation_id: String,
    pub work_id: String,
    pub max_tokens: u64,
    /// Pre-dispatch cost ceiling. Exact decimal — never f64.
    pub max_cost_usd: Decimal,
    pub max_wall_seconds: u64,
    pub reserved_at_secs: u64,
    pub state: ReservationState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReservationState {
    Active,
    /// Actual cost stored as `Decimal::to_string()` to keep `Eq` derivable.
    Reconciled {
        actual_cost_usd: String,
    },
    Cancelled,
    Overrun {
        actual_cost_usd: String,
    },
}

#[derive(Debug, Error)]
pub enum BudgetReservationError {
    #[error("reservation {0} not found")]
    NotFound(String),

    #[error("budget overrun: reserved {reserved}, actual {actual}")]
    Overrun { reserved: String, actual: String },

    #[error("reservation {0} already reconciled or cancelled")]
    AlreadyTerminal(String),

    #[error("max_cost_usd must be positive")]
    InvalidBudget,
}

// ── Store ─────────────────────────────────────────────────────────────────────

pub struct BudgetReservationStore {
    reservations: Mutex<HashMap<String, BudgetReservation>>,
}

impl Default for BudgetReservationStore {
    fn default() -> Self {
        Self::new()
    }
}

impl BudgetReservationStore {
    pub fn new() -> Self {
        Self {
            reservations: Mutex::new(HashMap::new()),
        }
    }

    /// Reserve budget before dispatching to an executor.
    ///
    /// Returns the new `reservation_id` (UUID v7).
    pub fn reserve(
        &self,
        work_id: String,
        max_tokens: u64,
        max_cost_usd: Decimal,
        max_wall_seconds: u64,
    ) -> Result<String, BudgetReservationError> {
        if max_cost_usd <= Decimal::ZERO {
            return Err(BudgetReservationError::InvalidBudget);
        }

        let reservation_id = Uuid::now_v7().to_string();
        let reserved_at_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let reservation = BudgetReservation {
            reservation_id: reservation_id.clone(),
            work_id,
            max_tokens,
            max_cost_usd,
            max_wall_seconds,
            reserved_at_secs,
            state: ReservationState::Active,
        };

        self.reservations
            .lock()
            .insert(reservation_id.clone(), reservation);

        Ok(reservation_id)
    }

    /// Reconcile actual cost against the reserved ceiling.
    ///
    /// - If `actual_cost_usd <= max_cost_usd`: transitions to `Reconciled` and returns `Ok`.
    /// - If `actual_cost_usd > max_cost_usd`: transitions to `Overrun` and returns `Err(Overrun)`.
    /// - Already-terminal reservations return `Err(AlreadyTerminal)`.
    pub fn reconcile(
        &self,
        reservation_id: &str,
        actual_cost_usd: Decimal,
    ) -> Result<BudgetReservation, BudgetReservationError> {
        let mut map = self.reservations.lock();

        let entry = map
            .get_mut(reservation_id)
            .ok_or_else(|| BudgetReservationError::NotFound(reservation_id.to_string()))?;

        if entry.state != ReservationState::Active {
            return Err(BudgetReservationError::AlreadyTerminal(
                reservation_id.to_string(),
            ));
        }

        if actual_cost_usd > entry.max_cost_usd {
            entry.state = ReservationState::Overrun {
                actual_cost_usd: actual_cost_usd.to_string(),
            };
            let snapshot = entry.clone();
            return Err(BudgetReservationError::Overrun {
                reserved: snapshot.max_cost_usd.to_string(),
                actual: actual_cost_usd.to_string(),
            });
        }

        entry.state = ReservationState::Reconciled {
            actual_cost_usd: actual_cost_usd.to_string(),
        };
        Ok(entry.clone())
    }

    /// Cancel an active reservation.
    pub fn cancel(&self, reservation_id: &str) -> Result<(), BudgetReservationError> {
        let mut map = self.reservations.lock();

        let entry = map
            .get_mut(reservation_id)
            .ok_or_else(|| BudgetReservationError::NotFound(reservation_id.to_string()))?;

        if entry.state != ReservationState::Active {
            return Err(BudgetReservationError::AlreadyTerminal(
                reservation_id.to_string(),
            ));
        }

        entry.state = ReservationState::Cancelled;
        Ok(())
    }

    pub fn get(&self, reservation_id: &str) -> Option<BudgetReservation> {
        self.reservations.lock().get(reservation_id).cloned()
    }

    pub fn reservation_count(&self) -> usize {
        self.reservations.lock().len()
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn store() -> BudgetReservationStore {
        BudgetReservationStore::new()
    }

    #[test]
    fn reserve_creates_active_reservation() {
        let s = store();
        let id = s
            .reserve("w1".into(), 1000, dec!(0.05), 60)
            .expect("reserve should succeed");

        let r = s.get(&id).expect("reservation should exist");
        assert_eq!(r.state, ReservationState::Active);
        assert_eq!(r.work_id, "w1");
        assert_eq!(r.max_tokens, 1000);
        assert_eq!(r.max_cost_usd, dec!(0.05));
        assert_eq!(r.max_wall_seconds, 60);
    }

    #[test]
    fn reconcile_within_budget_succeeds() {
        let s = store();
        let id = s
            .reserve("w2".into(), 500, dec!(1.00), 30)
            .expect("reserve");

        let r = s
            .reconcile(&id, dec!(0.75))
            .expect("reconcile should succeed");
        assert!(
            matches!(r.state, ReservationState::Reconciled { ref actual_cost_usd } if actual_cost_usd == "0.75")
        );
    }

    #[test]
    fn reconcile_overrun_returns_error_and_state_overrun() {
        let s = store();
        let id = s
            .reserve("w3".into(), 500, dec!(0.50), 30)
            .expect("reserve");

        let err = s
            .reconcile(&id, dec!(0.75))
            .expect_err("should return overrun error");

        assert!(
            matches!(err, BudgetReservationError::Overrun { .. }),
            "expected Overrun error, got: {err}"
        );

        // State must have transitioned to Overrun even though Err was returned.
        let r = s.get(&id).expect("reservation must still exist");
        assert!(
            matches!(r.state, ReservationState::Overrun { ref actual_cost_usd } if actual_cost_usd == "0.75"),
            "expected Overrun state, got: {:?}",
            r.state
        );
    }

    #[test]
    fn cancel_active_reservation() {
        let s = store();
        let id = s
            .reserve("w4".into(), 200, dec!(0.10), 10)
            .expect("reserve");

        s.cancel(&id).expect("cancel should succeed");

        let r = s.get(&id).expect("reservation must exist after cancel");
        assert_eq!(r.state, ReservationState::Cancelled);
    }

    #[test]
    fn double_reconcile_returns_already_terminal() {
        let s = store();
        let id = s
            .reserve("w5".into(), 100, dec!(2.00), 60)
            .expect("reserve");

        s.reconcile(&id, dec!(1.00)).expect("first reconcile");

        let err = s
            .reconcile(&id, dec!(1.50))
            .expect_err("second reconcile should fail");

        assert!(
            matches!(err, BudgetReservationError::AlreadyTerminal(_)),
            "expected AlreadyTerminal, got: {err}"
        );
    }

    #[test]
    fn invalid_budget_rejected() {
        let s = store();

        let err_zero = s
            .reserve("w6".into(), 100, dec!(0), 10)
            .expect_err("zero budget should fail");
        assert!(matches!(err_zero, BudgetReservationError::InvalidBudget));

        let err_neg = s
            .reserve("w6".into(), 100, dec!(-1.00), 10)
            .expect_err("negative budget should fail");
        assert!(matches!(err_neg, BudgetReservationError::InvalidBudget));
    }
}
