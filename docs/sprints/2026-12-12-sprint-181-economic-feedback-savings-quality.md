# Sprint 181 — Economic feedback: savings + quality yield

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

Two economic signals that are currently recorded but inert are wired into the mint path. (1) Cost savings modulate mint rate: `record_call_with_baseline()` in `urace-benchmarking` now also calls `CreditLedger::adjust_mint_rate(savings_pct)` — mint rate multiplier = `1.0 + clamp(savings_pct - 0.30, 0.0, 0.50)`. (2) Quality score modulates yield: mint amount = `max(score_delta * quality_multiplier, 1)` where `quality_multiplier = quality_score / 100.0` clamped to `[0.5, 2.0]`. Both changes are additive — existing tests must still pass. Savings above the 30% floor make the system incrementally more rewarding; high quality multiplies yield.

## Background

- `urace-benchmarking/src/cost_savings.rs` — `record_call_with_baseline()` computes savings but returns them without acting on mint rate
- `urace-ledger/src/credit_ledger.rs` — `CreditLedger`; no `adjust_mint_rate()` method
- `urace-ledger/src/tokenomics.rs` — mint amount computation; quality score not used as multiplier
- `urace/tests/` — economic feedback test file absent

## Changes required

### `urace-ledger/src/credit_ledger.rs`

Add `adjust_mint_rate(savings_pct: f64)` method. Internally stores `mint_rate_multiplier: f64` (default 1.0). Formula: `multiplier = 1.0 + (savings_pct - 0.30).clamp(0.0, 0.50)`. Multiplier is applied in `credit()` as a scaling factor on the base mint amount. The multiplier is not persisted across restarts — it resets to 1.0 on cold start and is re-established from live savings data within a few cycles.

### `urace-benchmarking/src/cost_savings.rs`

After computing `savings_pct` in `record_call_with_baseline()`, call `credit_ledger.adjust_mint_rate(savings_pct)` if a `CreditLedger` reference is available. The reference is passed as an `Option<&mut CreditLedger>` parameter; existing callers that pass `None` are unchanged.

### `urace-ledger/src/tokenomics.rs`

In the mint amount formula, add `quality_multiplier = (quality_score as f64 / 100.0).clamp(0.5, 2.0)`. Mint amount becomes `max((score_delta as f64 * quality_multiplier) as u64, 1)`. This ensures a zero-delta goal still mints at least 1 unit when quality is high, and a low-quality result is penalised to 50% of base yield.

### `urace/tests/economic_feedback.rs`

New test file with two tests:
- `savings_modulates_mint_rate`: set savings to 60% → assert `mint_rate_multiplier` is 1.30 (savings 60%, floor 30%, delta 30%, capped at 50% → 1.0 + 0.30 = 1.30)
- `quality_scales_yield`: score_delta=10, quality_score=150 → assert mint amount is clamped at 2.0× = 20; quality_score=40 → assert mint amount is 0.5× = 5

## Acceptance criteria

```sh
cargo test -p urace --test economic_feedback -- savings_modulates_mint_rate && cargo test -p urace --test economic_feedback -- quality_scales_yield
```

## What this closes

G131 — cost savings and quality score are recorded but never influence how much gets minted; the economic model has no feedback loop between operational efficiency and reward.

## Dependencies

Sprint 180
