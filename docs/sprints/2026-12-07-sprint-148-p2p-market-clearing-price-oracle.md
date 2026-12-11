# Sprint 148 — P2P market clearing price oracle

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`WorkMarket::market_clearing_price(capability: &str) -> Option<f64>` returns the median bid cost (in UCR) across all recent bids for the given capability. When fewer than 3 live bids exist, returns `None` and the CLI prints "insufficient market data". `urace market price --capability <skill>` exposes this via a new subcommand.

## Background

`select_best_bid()` in `urace-work/src/work_market.rs` performs greedy bid selection — it picks the cheapest accepted bid but never aggregates across bids to report a market price. The 30% savings claim in `urace-benchmarking/src/cost_savings.rs` is computed against a compiled pricing table, not live market data. With Cycle 9 live peers available, in-flight bid records now carry real costs and can be aggregated.

`WorkMarket` already holds pending and in-flight jobs with associated bid metadata. The median over `bid.cost_ucr` for all bids matching a capability tag in a configurable recent window (last 300 s) is the minimal market clearing signal.

## Changes required

### `core/crates/urace-work/src/work_market.rs`

Add to `WorkMarket`:

```rust
/// Returns the median bid cost in UCR for `capability` across recent bids.
/// Returns None when fewer than 3 live bids are available.
pub fn market_clearing_price(&self, capability: &str) -> Option<f64> {
    let mut costs: Vec<f64> = self.recent_bids_for_capability(capability, 300);
    if costs.len() < 3 {
        return None;
    }
    costs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(costs[costs.len() / 2])
}
```

Add `recent_bids_for_capability(capability: &str, window_secs: u64) -> Vec<f64>` as a private helper that filters the bid log by capability tag and timestamp.

### `core/crates/urace/src/main.rs` (or `cli/market.rs`)

New subcommand `urace market price --capability <skill>`:

```
MarketPrice { capability: String }
```

Handler calls `work_market.market_clearing_price(&capability)`, prints the value or "insufficient market data (need ≥ 3 bids for '<capability>')".

## Acceptance criteria

```sh
cargo test -p urace-work -- market_clearing_price_median_of_bids
cargo test -p urace-work -- market_clearing_price_returns_none_below_threshold
cargo test --workspace
```

`market_clearing_price_median_of_bids`: seeds 5 bids for "code-gen" with known costs, asserts median returned.
`market_clearing_price_returns_none_below_threshold`: seeds 2 bids, asserts `None`.

## What this closes

The 30% savings floor in `urace-benchmarking/src/cost_savings.rs` is computed against a compiled pricing table, not live market data. With Cycle 9 live peers, real bid costs exist for the first time. This sprint makes the actual market price visible — both to operators via the CLI and to the savings baseline computation. Without it, the savings claim remains a formula over synthetic inputs.

## Dependencies

Sprints 121–127 (live peer bid data), Sprint 120 (MVP baseline)
