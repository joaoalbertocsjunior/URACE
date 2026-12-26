# urace-cost

## Role
Executor-agnostic LLM cost tracking, pricing table, borrow curve, budget reservation, auto-tuner, savings stack.

## Entry points
- src/lib.rs — module exports.
- src/cost_model.rs, src/cost_type.rs, src/cost_adapter.rs — pricing abstractions.
- src/cost_tracker.rs — per-run accounting.
- src/token_budget.rs, src/budget_reservation.rs — pre-dispatch reservation.
- src/borrow_curve.rs, src/rate.rs — borrow pricing curve and rates.
- src/baseline.rs, src/savings_stack.rs, src/auto_tuner.rs — baselines and dynamic tuning.

## Local commands
cd core && cargo build -p urace-cost -j1
cd core && cargo test --lib -p urace-cost -j1

## Pitfalls
- Monetary math uses rust_decimal — never convert to f64 for pricing math.
- Budget reservation must bracket the dispatch call; leaked reservations silently inflate cost.
- Pricing table is per-model; new executors must register in cost_adapter before dispatch.
