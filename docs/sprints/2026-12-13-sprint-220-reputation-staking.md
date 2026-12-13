# Sprint 220 — Reputation Staking (`urace token stake`)

**Gap closed:** G166 — reputation staking is design-only; `urace token stake` absent  
**Date:** 2026-12-13

## Changes
- `cli_settlement.rs`: `stake_collateral()` persists staked amount to `state/staked_collateral.json` with cumulative add; `read_staked_collateral()` reads current total; `Stake` arm now calls `stake_collateral()`

## Tests
- `stake_increases_routing_priority` — before stake: SybilGate returns `InsufficientCollateral`; after stake: returns `Allowed` when collateral meets minimum
- `stake_accumulates_across_calls` — two stake calls → total is sum
