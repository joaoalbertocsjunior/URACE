# Sprint 290 — TriggerChain + market_signal_id on Goal

**Date:** 2026-12-13  **Closes:** G180

`urace-goals/src/goal.rs` — `Goal` gains: `trigger_chain: Vec<String>` (ordered list of event IDs from root market signal to this goal), `market_signal_id: Option<String>` (ID of the WorkMarket bid window that motivated creation). `auto_goals.rs` — when goal created from `market_clearing_price()` signal, sets `market_signal_id`. `outcome_miner.rs` — `AutoGoalEngine::suggest_from_outcomes()` populates `trigger_chain` from parent goal's chain + outcome record ID. `failure_detector.rs` — escalation goal inherits parent `trigger_chain` + appends failure record ID. Tests: `goal_carries_trigger_chain_from_outcome_miner`, `market_derived_goal_has_signal_id`, `escalation_goal_inherits_chain`.
