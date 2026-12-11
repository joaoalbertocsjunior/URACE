# Sprint 149 — Dynamic cost savings baseline from live market data

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`record_call_with_baseline()` in `cost_savings.rs` / `cost_tracker.rs` gains an optional `live_market_price: Option<f64>` parameter. When `Some`, it replaces the compiled pricing table as the `direct_usd` baseline. Standalone mode (no live price) is unchanged — the 30% CI floor still passes. `urace status --full` reports whether savings are computed from "live market" or "static table".

## Background

`urace-benchmarking/src/cost_savings.rs` computes `direct_usd` from a compiled pricing table inside `record_call_with_baseline()`. This is intentional for standalone mode — it prevents callers from inflating savings by supplying a high baseline. With Sprint 148's `market_clearing_price()` available, the runtime loop can supply a live price that is aggregated from real peer bids rather than caller-supplied.

The 30% CI floor in `urace-benchmarking/tests/real_p2p_savings.rs` (146 lines) must continue to pass in standalone mode where `live_market_price` is `None`.

## Changes required

### `core/crates/urace-benchmarking/src/cost_savings.rs`

Extend signature:

```rust
pub fn record_call_with_baseline(
    &mut self,
    model: &str,
    task_id: &str,
    // ... existing params ...
    live_market_price: Option<f64>,
) -> SavingsRecord {
    let direct_usd = live_market_price
        .unwrap_or_else(|| self.pricing_table.direct_cost(model, input_tokens, output_tokens));
    // ... rest unchanged
}
```

Add `savings_source: SavingsSource` to `SavingsRecord`:

```rust
pub enum SavingsSource { LiveMarket, StaticTable }
```

### `core/crates/urace/src/runtime_loop/`

Pass `ctx.work_market.market_clearing_price(&capability)` as `live_market_price` where `record_call_with_baseline` is called.

### `urace status --full` output

Add line: `savings_source: live_market | static_table`.

## Acceptance criteria

```sh
cargo test -p urace-benchmarking -- real_p2p_savings
cargo test -p urace-benchmarking -- live_market_savings_overrides_static
cargo test --workspace
```

`real_p2p_savings` still passes (30% floor, `live_market_price = None`).
`live_market_savings_overrides_static`: passes `Some(0.05)` as live price, asserts `SavingsSource::LiveMarket` and `direct_usd == 0.05`.

## What this closes

The `record_call_with_baseline` path in `cost_tracker.rs` computes `direct_usd` from a compiled pricing table. This is tamper-resistant but not empirically grounded once live bid data exists. Sprint 149 replaces the static floor with the live median from Sprint 148's `market_clearing_price()`. The savings claim becomes a comparison between what was actually paid vs. what the market would have charged.

## Dependencies

Sprint 148 (market_clearing_price oracle)
