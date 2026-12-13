# Sprint 182 — Feature equity → goal priority + single-node market fallback

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

Two disconnects in the economic layer are fixed. (1) `SetEquityLedger::borrow_set()` on success now emits a `FeatureBorrowed` event; `AutoGoalEngine` listens and boosts priority of goals whose scope matches the borrowed feature set's tags — connecting feature adoption to what gets worked on next. (2) `WorkMarket::market_clearing_price()` currently returns `None` when fewer than 3 bids exist, silently degrading single-node deployments. It now falls back to a blended static estimate (geometric mean of all known bid prices in the session, minimum 1 bid) rather than returning `None`.

## Background

- `urace-exchange/src/set_equity.rs` — `SetEquityLedger::borrow_set()`; no event emission on success
- `urace-goals/src/auto_goals.rs` — `AutoGoalEngine`; no `FeatureBorrowed` listener
- `urace-work/src/work_market.rs` — `market_clearing_price()`; returns `None` when bid count < 3
- `urace/tests/` — equity/goal priority test file absent

## Changes required

### `urace-exchange/src/set_equity.rs`

After a successful `borrow_set()`: emit a `FeatureBorrowed` event via a `tokio::sync::broadcast::Sender<ExchangeEvent>` stored on `SetEquityLedger`. `ExchangeEvent::FeatureBorrowed` carries the feature set's `tags: Vec<String>`. The sender is optional; if `None`, emission is a no-op.

### `urace-goals/src/auto_goals.rs`

Add `handle_feature_borrowed(tags: &[String], goal_store: &mut GoalStore)` method. For each tag that matches a pending goal's scope (case-insensitive prefix match), boost that goal's priority by 15 (clamped to 100). No §62z gate needed — this is a priority adjustment, not a new goal creation.

### `urace-work/src/work_market.rs`

In `market_clearing_price(capability: &str)`: if fewer than 3 bids exist but at least 1 exists, compute geometric mean of all available bid prices for the session and return it as a `Some(price)`. If 0 bids exist, return `None` unchanged. Document the fallback in a comment.

### `urace/tests/equity_goal_priority.rs`

New test file with two tests:
- `feature_borrow_boosts_goal_priority`: create a `GoalStore` with a `"coverage"` scope goal at priority 50; emit `FeatureBorrowed` with tag `"coverage"`; assert goal priority is now 65
- `single_node_market_price_fallback`: insert 1 bid at 100 UCR; call `market_clearing_price("test-cap")`; assert returns `Some(100)`

Also add `single_node_market_price_fallback` to `urace-work` crate tests.

## Acceptance criteria

```sh
cargo test -p urace --test equity_goal_priority -- feature_borrow_boosts_goal_priority && cargo test -p urace-work -- single_node_market_price_fallback
```

## What this closes

G132 — feature equity adoption is disconnected from goal priority so borrowing a capability never signals what should be worked on; and single-node market price degrades silently with no fallback estimate.

## Dependencies

Sprint 181
