# Sprint 319 — P2P market KPI command

**Date:** 2026-12-13  **Closes:** G210  **Status:** Done

`urace-work/src/work_market.rs` — new query methods: `bid_volume_last_n_secs(capability: &str, secs: u64) -> usize`; `clearing_price_history(capability: &str, bucket_secs: u64, buckets: usize) -> Vec<(u64, f64)>` (timestamp, median price per bucket); `peer_count_by_reputation_tier(reputation_store: &ReputationStore) -> BTreeMap<ReputationTier, usize>` where `ReputationTier` = High (score > 0.8) / Medium / Low / Unknown; `borrow_supply_ratio(capability: &str) -> Option<f64>` (borrows in last 300s / supply bids in last 300s).

`urace-ledger/src/ledger_reputation.rs` — `ReputationTier` enum + `tier_for_score(score: f64) -> ReputationTier`.

`urace/src/cli_integration.rs` — `urace kpi market [--capability <cap>] [--window <secs>]` prints: bid volume (last window), clearing price trend (table of buckets), peer count by reputation tier, borrow/supply ratio. When no `--capability` given: shows aggregate across all seen capabilities. Scoped to P2P market data only — not mixed with goal or cost KPIs (those are `urace kpi roi` / `urace kpi savings-by-class`).

Tests: `bid_volume_counts_recent_bids`; `clearing_price_history_buckets_correctly`; `peer_reputation_tier_distribution`; `borrow_supply_ratio_above_one_means_demand_exceeds_supply`.
