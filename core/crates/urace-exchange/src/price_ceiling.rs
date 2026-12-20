//! PR-C: `BorrowPriceCeiling` — apply the ≤10% executor median ceiling to borrow prices.

use thiserror::Error;

/// Error returned when a borrow price exceeds the PR-C ceiling.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CeilingError {
    #[error(
        "borrow price {price} exceeds ceiling {ceiling} ({ceiling_pct}% of executor cost {executor_cost})"
    )]
    Exceeded {
        price: u64,
        ceiling: u64,
        ceiling_pct: u64,
        executor_cost: u64,
    },
}

/// Enforce a borrow price ceiling expressed as a percentage of executor median cost.
pub trait BorrowPriceCeiling {
    /// Clamp `price_ucr` to `ceiling_pct`% of `executor_cost_ref`.
    ///
    /// Returns the (possibly reduced) price on success, or `CeilingError::Exceeded`
    /// when the price exceeds the ceiling and the caller needs to know that it was
    /// violated before accepting the value.
    fn apply_ceiling(
        &self,
        price_ucr: u64,
        executor_cost_ref: u64,
        ceiling_pct: u64,
    ) -> Result<u64, CeilingError>;
}

/// Default implementation: clamps to the ceiling and returns `Err` when reduction occurred.
pub struct DefaultBorrowPriceCeiling;

impl BorrowPriceCeiling for DefaultBorrowPriceCeiling {
    fn apply_ceiling(
        &self,
        price_ucr: u64,
        executor_cost_ref: u64,
        ceiling_pct: u64,
    ) -> Result<u64, CeilingError> {
        if executor_cost_ref == 0 || ceiling_pct == 0 {
            return Ok(price_ucr);
        }
        let ceiling = executor_cost_ref.saturating_mul(ceiling_pct) / 100;
        if price_ucr > ceiling {
            Err(CeilingError::Exceeded {
                price: price_ucr,
                ceiling,
                ceiling_pct,
                executor_cost: executor_cost_ref,
            })
        } else {
            Ok(price_ucr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ceiling() -> DefaultBorrowPriceCeiling {
        DefaultBorrowPriceCeiling
    }

    #[test]
    fn price_at_ceiling_is_accepted() {
        // executor_cost=1000, ceiling_pct=10 → ceiling=100; price=100 → accepted.
        assert_eq!(ceiling().apply_ceiling(100, 1_000, 10), Ok(100));
    }

    #[test]
    fn price_below_ceiling_is_accepted() {
        assert_eq!(ceiling().apply_ceiling(50, 1_000, 10), Ok(50));
    }

    #[test]
    fn price_above_ceiling_returns_exceeded() {
        let result = ceiling().apply_ceiling(500, 1_000, 10);
        assert_eq!(
            result,
            Err(CeilingError::Exceeded {
                price: 500,
                ceiling: 100,
                ceiling_pct: 10,
                executor_cost: 1_000,
            })
        );
    }

    #[test]
    fn zero_executor_cost_ref_passes_through() {
        // No reference available → no ceiling applied.
        assert_eq!(ceiling().apply_ceiling(999_999, 0, 10), Ok(999_999));
    }

    #[test]
    fn zero_ceiling_pct_passes_through() {
        assert_eq!(ceiling().apply_ceiling(999_999, 1_000, 0), Ok(999_999));
    }

    #[test]
    fn ceiling_error_message_contains_all_fields() {
        let err = CeilingError::Exceeded {
            price: 500,
            ceiling: 100,
            ceiling_pct: 10,
            executor_cost: 1_000,
        };
        let msg = err.to_string();
        assert!(msg.contains("500"), "message must include price");
        assert!(msg.contains("100"), "message must include ceiling");
        assert!(msg.contains("10"), "message must include ceiling_pct");
        assert!(msg.contains("1000"), "message must include executor_cost");
    }
}
