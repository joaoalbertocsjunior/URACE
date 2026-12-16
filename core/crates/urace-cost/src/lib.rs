//! `urace-cost` — executor-agnostic LLM cost tracking and pricing table.
//!
//! # Key invariant
//! Pricing is a compiled table — no external API call (no litellm).
//! All cost calculations are local.
//!
//! # Modules
//! - [`cost_model`] — LLM pricing table (HashMap-based, extensible at runtime)
//! - [`cost_adapter`] — `CostAdapter` trait + `DefaultCostAdapter` / `NullCostAdapter`
//! - [`cost_tracker`] — `CostRecord`, `CostLedger`

pub mod auto_tuner;
pub mod token_budget;
pub mod budget_reservation;
pub mod baseline;
pub mod borrow_curve;
pub mod cost_adapter;
pub mod cost_model;
pub mod cost_tracker;
pub mod cost_type;
pub mod rate;
pub mod savings_stack;

pub use auto_tuner::{AutoTuner, PerformanceRecord, static_fit_score};
pub use token_budget::{TokenBudgetTracker, TokenUsageRecord};
pub use budget_reservation::{
    BudgetReservation, BudgetReservationError, BudgetReservationStore, ReservationState,
};
pub use baseline::{
    CostComparison, DirectCallBaseline, BaselineError,
    MIN_NET_SAVINGS_BPS, PROTOCOL_FEE_BPS, BORROW_COST_CEILING_FRACTION,
};
pub use borrow_curve::{
    compute_alpha, epoch_price_ucr, implement_overhead_fraction,
    ALPHA_MIN, ALPHA_MAX, R_PIVOT, MIN_EPOCH_PRICE_UCR,
    IMPLEMENT_OVERHEAD_BASE, IMPLEMENT_OVERHEAD_PER_DEP,
    IMPLEMENT_OVERHEAD_MAX, MAX_PROVEN_DEPS,
};
pub use cost_adapter::{CostAdapter, DefaultCostAdapter, NullCostAdapter};
pub use cost_model::{ModelRates, PricingError, PricingTable};
pub use cost_tracker::{CostLedger, CostRecord, P2pBorrowParams};
pub use cost_type::CostType;
pub use rate::{UcrUsdRate, UCR_TO_USD_DEFAULT};
pub use savings_stack::SavingsStack;
