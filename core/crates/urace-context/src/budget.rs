//! Byte budgets for context layers.
//!
//! Each scope gets a hard byte ceiling and the aggregate across all four
//! scopes is capped as well. Budgets are enforced on the *canonical* byte
//! length, not the source markdown, so whitespace tricks cannot inflate
//! what the executor sees.
//!
//! Defaults (design §B):
//!
//! | Scope    | Budget (bytes) |
//! |----------|----------------|
//! | Node     | 4 096          |
//! | Product  | 8 192          |
//! | Module   | 2 048          |
//! | Overlay  | 2 048          |
//! | Aggregate ≤ 20 480                 |
//!
//! Operators may override via [`ByteBudget::custom`] but never above the
//! fail-closed ceiling [`MAX_PER_SCOPE_BYTES`] or [`MAX_AGGREGATE_BYTES`].

use crate::types::ContextScope;
use thiserror::Error;

/// Node scope default budget.
pub const DEFAULT_NODE_BUDGET_BYTES: usize = 4 * 1024;
/// Product scope default budget.
pub const DEFAULT_PRODUCT_BUDGET_BYTES: usize = 8 * 1024;
/// Module scope default budget.
pub const DEFAULT_MODULE_BUDGET_BYTES: usize = 2 * 1024;
/// Overlay scope default budget.
pub const DEFAULT_OVERLAY_BUDGET_BYTES: usize = 2 * 1024;
/// Aggregate default budget across all four scopes.
pub const DEFAULT_AGGREGATE_BUDGET_BYTES: usize = 20 * 1024;

/// Fail-closed ceiling on any per-scope override.
pub const MAX_PER_SCOPE_BYTES: usize = 16 * 1024;
/// Fail-closed ceiling on any aggregate override.
pub const MAX_AGGREGATE_BYTES: usize = 32 * 1024;

/// Per-scope + aggregate byte ceilings. Immutable once constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ByteBudget {
    node: usize,
    product: usize,
    module: usize,
    overlay: usize,
    aggregate: usize,
}

impl ByteBudget {
    /// Returns the operator-friendly defaults.
    pub const fn defaults() -> Self {
        Self {
            node: DEFAULT_NODE_BUDGET_BYTES,
            product: DEFAULT_PRODUCT_BUDGET_BYTES,
            module: DEFAULT_MODULE_BUDGET_BYTES,
            overlay: DEFAULT_OVERLAY_BUDGET_BYTES,
            aggregate: DEFAULT_AGGREGATE_BUDGET_BYTES,
        }
    }

    /// Construct a custom budget. Fails if any field is zero, exceeds the
    /// per-scope ceiling, or if the aggregate exceeds the aggregate ceiling
    /// or is below the sum of individual scopes.
    pub fn custom(
        node: usize,
        product: usize,
        module: usize,
        overlay: usize,
        aggregate: usize,
    ) -> Result<Self, BudgetError> {
        if node == 0 || product == 0 || module == 0 || overlay == 0 {
            return Err(BudgetError::ScopeBudgetZero);
        }
        if node > MAX_PER_SCOPE_BYTES
            || product > MAX_PER_SCOPE_BYTES
            || module > MAX_PER_SCOPE_BYTES
            || overlay > MAX_PER_SCOPE_BYTES
        {
            return Err(BudgetError::ScopeBudgetOverflow {
                limit: MAX_PER_SCOPE_BYTES,
            });
        }
        if aggregate > MAX_AGGREGATE_BYTES {
            return Err(BudgetError::AggregateBudgetOverflow {
                limit: MAX_AGGREGATE_BYTES,
            });
        }
        let sum = node
            .checked_add(product)
            .and_then(|v| v.checked_add(module))
            .and_then(|v| v.checked_add(overlay))
            .ok_or(BudgetError::AggregateOverflow)?;
        if aggregate < sum {
            return Err(BudgetError::AggregateBelowSum { sum, aggregate });
        }
        Ok(Self {
            node,
            product,
            module,
            overlay,
            aggregate,
        })
    }

    pub const fn scope(&self, scope: ContextScope) -> usize {
        match scope {
            ContextScope::Node => self.node,
            ContextScope::Product => self.product,
            ContextScope::Module => self.module,
            ContextScope::Overlay => self.overlay,
        }
    }

    pub const fn aggregate(&self) -> usize {
        self.aggregate
    }

    /// Enforce that `byte_len` fits the budget for `scope`.
    pub fn check_scope(&self, scope: ContextScope, byte_len: usize) -> Result<(), BudgetError> {
        let limit = self.scope(scope);
        if byte_len > limit {
            return Err(BudgetError::ScopeBudgetExceeded {
                scope,
                limit,
                observed: byte_len,
            });
        }
        Ok(())
    }

    /// Enforce that the aggregate fits.
    pub fn check_aggregate(&self, total_len: usize) -> Result<(), BudgetError> {
        if total_len > self.aggregate {
            return Err(BudgetError::AggregateExceeded {
                limit: self.aggregate,
                observed: total_len,
            });
        }
        Ok(())
    }
}

impl Default for ByteBudget {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Reasons a byte budget can reject input. All variants are terminal (fail
/// closed) — the loader must treat any error as deny.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BudgetError {
    #[error("per-scope budget must be non-zero")]
    ScopeBudgetZero,
    #[error("per-scope budget exceeds MAX_PER_SCOPE_BYTES={limit}")]
    ScopeBudgetOverflow { limit: usize },
    #[error("aggregate budget exceeds MAX_AGGREGATE_BYTES={limit}")]
    AggregateBudgetOverflow { limit: usize },
    #[error("aggregate budget overflowed usize while summing scopes")]
    AggregateOverflow,
    #[error("aggregate budget ({aggregate}) below sum of per-scope budgets ({sum})")]
    AggregateBelowSum { sum: usize, aggregate: usize },
    #[error("scope {scope:?} exceeded budget: limit={limit}, observed={observed}")]
    ScopeBudgetExceeded {
        scope: ContextScope,
        limit: usize,
        observed: usize,
    },
    #[error("aggregate budget exceeded: limit={limit}, observed={observed}")]
    AggregateExceeded { limit: usize, observed: usize },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_sum_fits_aggregate() {
        let b = ByteBudget::defaults();
        let sum = b.scope(ContextScope::Node)
            + b.scope(ContextScope::Product)
            + b.scope(ContextScope::Module)
            + b.scope(ContextScope::Overlay);
        assert!(sum <= b.aggregate());
    }

    #[test]
    fn default_matches_defaults() {
        assert_eq!(ByteBudget::default(), ByteBudget::defaults());
    }

    #[test]
    fn scope_lookup_returns_configured_values() {
        let b = ByteBudget::defaults();
        assert_eq!(b.scope(ContextScope::Node), DEFAULT_NODE_BUDGET_BYTES);
        assert_eq!(b.scope(ContextScope::Product), DEFAULT_PRODUCT_BUDGET_BYTES);
        assert_eq!(b.scope(ContextScope::Module), DEFAULT_MODULE_BUDGET_BYTES);
        assert_eq!(b.scope(ContextScope::Overlay), DEFAULT_OVERLAY_BUDGET_BYTES);
    }

    #[test]
    fn check_scope_accepts_under_budget() {
        let b = ByteBudget::defaults();
        assert!(b.check_scope(ContextScope::Node, 10).is_ok());
    }

    #[test]
    fn check_scope_rejects_over_budget() {
        let b = ByteBudget::defaults();
        let err = b
            .check_scope(ContextScope::Module, DEFAULT_MODULE_BUDGET_BYTES + 1)
            .unwrap_err();
        assert!(matches!(err, BudgetError::ScopeBudgetExceeded { .. }));
    }

    #[test]
    fn check_aggregate_accepts_under_budget() {
        let b = ByteBudget::defaults();
        assert!(b.check_aggregate(100).is_ok());
    }

    #[test]
    fn check_aggregate_rejects_over_budget() {
        let b = ByteBudget::defaults();
        let err = b
            .check_aggregate(DEFAULT_AGGREGATE_BUDGET_BYTES + 1)
            .unwrap_err();
        assert!(matches!(err, BudgetError::AggregateExceeded { .. }));
    }

    #[test]
    fn custom_rejects_zero_scope() {
        let err = ByteBudget::custom(0, 100, 100, 100, 1000).unwrap_err();
        assert_eq!(err, BudgetError::ScopeBudgetZero);
    }

    #[test]
    fn custom_rejects_scope_over_ceiling() {
        let err = ByteBudget::custom(MAX_PER_SCOPE_BYTES + 1, 100, 100, 100, 100_000).unwrap_err();
        assert!(matches!(err, BudgetError::ScopeBudgetOverflow { .. }));
    }

    #[test]
    fn custom_rejects_aggregate_over_ceiling() {
        let err = ByteBudget::custom(100, 100, 100, 100, MAX_AGGREGATE_BYTES + 1).unwrap_err();
        assert!(matches!(err, BudgetError::AggregateBudgetOverflow { .. }));
    }

    #[test]
    fn custom_rejects_aggregate_below_sum() {
        let err = ByteBudget::custom(1000, 1000, 1000, 1000, 2000).unwrap_err();
        assert!(matches!(err, BudgetError::AggregateBelowSum { .. }));
    }

    #[test]
    fn custom_accepts_valid_override() {
        let b = ByteBudget::custom(1_000, 2_000, 500, 500, 5_000).unwrap();
        assert_eq!(b.scope(ContextScope::Node), 1_000);
        assert_eq!(b.aggregate(), 5_000);
    }
}
