# Sprint 170 — Set-level equity model

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

`SetEquityLedger` computes set borrow price as sum of constituent atom borrow prices with an anti-manipulation floor. Bundle-pricing manipulation — where a set is priced below the sum of its parts — is blocked structurally.

## Background

- `urace-exchange/src/feature_equity.rs:168-204` — `proportional_split(atom_id, amount)` per-atom
- `urace-work/src/work_market.rs:329-336` — `market_clearing_price()` returns median bid per capability (helper `recent_bids_for_capability` at line 311)
- Sprint 169 creates `FeatureSet`

## Changes required

### New file: `core/crates/urace-exchange/src/set_equity.rs`

```rust
pub struct SetEquityLedger {
    atom_ledger: Arc<FeatureEquityLedger>,
    market: Arc<WorkMarket>,
}

impl SetEquityLedger {
    pub fn set_borrow_price(&self, set: &FeatureSet) -> u64
    // sum of atom_borrow_price(atom_id) for each atom in set

    pub fn atom_borrow_price(&self, atom_id: &str) -> u64
    // market clearing price if available; else FeatureEquityLedger base price
    // anti-manipulation: if declared price < 10% of market clearing price,
    // floor it at market_clearing × 0.9

    pub fn proportional_split_for_set(
        &self,
        set: &FeatureSet,
        total_amount: u64,
    ) -> Vec<(String, u64)>
    // weight each atom equally (1/N), then split within atom by equity holders
}
```

### `core/crates/urace-exchange/src/lib.rs`

Export `set_equity` module and re-export `SetEquityLedger`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- set_equity
cargo test --workspace
```

Set price equals sum of parts. Manipulation attempt (atom declared at 5% of market price) is floored to 90% of market price.

## What this closes

G120 (set pricing allows bundle discount manipulation). Without a floor, an atom owner could collude to declare artificially low prices for atoms inside a set, making the composite set appear cheap while the actual market value of its components is much higher. The 10%/90% floor ties set pricing to observable market rates.

## Dependencies

Sprint 169
