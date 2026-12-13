# Sprint 180 — Cross-cycle goal learning

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

Goal priorities are updated between cycles based on mint outcomes. `GoalLearner` in `urace-goals/src/goal_learner.rs` reads the last N completed cycles from the HMAC-chained journal, computes which goal scopes yielded positive `score_delta`, and boosts priority of similar pending goals. Priority weights are persisted to `state/goal_weights.jsonl` (append-only, gitignored) for warm re-reads on restart. Cold-start reads the persisted weights before the first cycle. This prevents URACE from treating each cycle as independent when prior cycles already show which scopes reliably mint.

## Background

- `urace-ledger/src/journal.rs` — append-only HMAC-chained journal; cycle outcomes readable via replay
- `urace-goals/src/` — `GoalStore` with priority field on each goal; no learning logic
- `urace/src/runtime_loop/loop_context.rs` — `LoopContext::new()` startup; weights should be loaded here
- `state/goal_weights.jsonl` — new state file; must be listed in `.gitignore`

## Changes required

### New file: `urace-goals/src/goal_learner.rs`

`GoalLearner` struct with:
- `weights: HashMap<String, f32>` — per-scope priority multiplier; default 1.0
- `learn_from_journal(journal: &Journal, last_n: usize)` — reads up to `last_n` mint events; for each scope with `score_delta > 0`, increments weight by 0.1 (capped at 2.0); for `score_delta <= 0`, decrements by 0.05 (floored at 0.5)
- `apply_to_goals(goals: &mut Vec<Goal>)` — multiplies each pending goal's base priority by its scope's weight, clamped to [1, 100]
- `persist(path: &Path) -> Result<()>` — appends current weights as a JSONL row
- `load(path: &Path) -> Result<Self>` — reads last row from JSONL; falls back to defaults if file absent

### `urace/src/runtime_loop/loop_context.rs`

In `LoopContext::new()`: call `GoalLearner::load("state/goal_weights.jsonl")` and store in context. After each cycle completes with a mint event: call `learner.learn_from_journal(...)` and `learner.persist(...)`.

### `state/goal_weights.jsonl`

New state file. Add to `.gitignore` alongside other `state/*.jsonl` entries.

### `urace/tests/goal_learning.rs`

New test file. Test `mint_signal_reprioritizes_goals`: simulate 5 journal entries where scope `"coverage"` has `score_delta > 0`; call `learn_from_journal`; call `apply_to_goals` on a list containing a `"coverage"` pending goal and a `"general"` pending goal; assert the `"coverage"` goal's adjusted priority is higher than the `"general"` goal's.

## Acceptance criteria

```sh
cargo test -p urace --test goal_learning -- mint_signal_reprioritizes_goals
```

## What this closes

G130 — goal priorities are static; URACE repeats the same priority ordering regardless of which scopes have produced positive mint outcomes in prior cycles.

## Dependencies

Sprints 178–179
