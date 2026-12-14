# Sprint 303 — Market price → goal priority wiring

**Date:** 2026-12-13  **Closes:** G193  **Status:** Done

`urace-goals/src/goal.rs` — `Goal` gains `base_priority: u8` (set once at creation equal to initial `priority`, never mutated). `apply_market_signal(boost: u8)` sets `self.priority = min(100, self.base_priority + boost)` — idempotent and reversible: when boost drops to 0 (zero bids), priority returns to `base_priority`. All existing Goal constructors set `base_priority = priority`. `#[serde(default)] base_priority: u8` on the struct; old goals without it default to `base_priority = priority` via a `#[serde(deserialize_with)]` fallback that sets `base_priority = priority` when field absent.

`urace-work/src/work_market.rs` — `market_priority_signal(capability: &str) -> u8`: computes `market_clearing_price(capability)`; compares to static `CostModel` baseline; maps excess to [0, 30] (`min(30, (price/baseline - 1.0) * 60.0) as u8`); returns 0 when < 1 bid (not `Option` — 0 boost means reset to base, which is the correct behavior when market demand drops).

`urace/src/runtime_loop/cycle.rs` — each cycle, for every pending goal: call `market_priority_signal(goal.scope)` when `auto_tune.market_priority_boost` enabled; call `goal.apply_market_signal(signal)`. Works correctly: zero signal resets priority to base; positive signal applies boost idempotently.

Tests: `goal_priority_boosted_by_market_signal`; `boost_reset_to_base_when_signal_zero`; `base_priority_never_mutated`; `no_boost_when_toggle_disabled`.
