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
pub mod baseline;
pub mod borrow_curve;
pub mod budget_reservation;
pub mod cost_adapter;
pub mod cost_model;
pub mod cost_tracker;
pub mod cost_type;
pub mod rate;
pub mod savings_stack;
pub mod token_budget;

pub use auto_tuner::{static_fit_score, AutoTuner, PerformanceRecord};
pub use baseline::{
    BaselineError, CostComparison, DirectCallBaseline, BORROW_COST_CEILING_FRACTION,
    MIN_NET_SAVINGS_BPS, PROTOCOL_FEE_BPS,
};
pub use borrow_curve::{
    compute_alpha, epoch_price_ucr, implement_overhead_fraction, ALPHA_MAX, ALPHA_MIN,
    IMPLEMENT_OVERHEAD_BASE, IMPLEMENT_OVERHEAD_MAX, IMPLEMENT_OVERHEAD_PER_DEP, MAX_PROVEN_DEPS,
    MIN_EPOCH_PRICE_UCR, R_PIVOT,
};
pub use budget_reservation::{
    BudgetReservation, BudgetReservationError, BudgetReservationStore, ReservationState,
};
pub use cost_adapter::{CostAdapter, DefaultCostAdapter, NullCostAdapter};
pub use cost_model::{ModelRates, PricingError, PricingTable};
pub use cost_tracker::{CostLedger, CostRecord, P2pBorrowParams};
pub use cost_type::CostType;
pub use rate::{UcrUsdRate, UCR_TO_USD_DEFAULT};
pub use savings_stack::SavingsStack;
pub use token_budget::{TokenBudgetTracker, TokenUsageRecord};
