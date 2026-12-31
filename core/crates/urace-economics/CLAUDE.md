# urace-economics

## Role
Token economics engine: bootstrap subsidy, mint vesting, treasury breaker, pool shares, redemption queue, sub-pools, duties separation, reserve oracle.

## Entry points
- src/lib.rs — module surface, UCR arithmetic helpers (no ledger-engine deps)
- src/bootstrap_subsidy.rs — dynamic bootstrap subsidy + anti-gaming + backing check
- src/mint_vesting.rs — mint-side linear vesting (`MintVestingLedger`)
- src/treasury_breaker.rs — circuit breaker, emits `EmergencyProposal::FreezeMinting`
- src/pool_shares.rs — `PoolShareRegistry::redeem()` market-value redemption
- src/redemption_queue.rs — tranche order: `GenesisFloor → StandardFloor → Contributor`
- src/sub_pools.rs — Operations / Insurance / Yield split
- src/duties.rs — separation of duties; src/reconciliation.rs, src/reserve_oracle.rs — reserve
- src/multi_party_payout.rs — split one reward across N contributors (bps weights, dust redistribution, idempotency)
- src/drift.rs — bonded commit-reveal `DriftBondLedger` + EMA `DriftMarket`
- src/drift_metrics.rs — lock-free `DriftMetrics` gauges + bps histogram (Drift #I)

## Local commands
cd core && cargo build -p urace-economics -j1
cd core && cargo test --lib -p urace-economics -j1

## Owned invariants
- Economic separation of duties: `duties.rs::check_contributor_not_verifier` forbids self-verification (Wave 9).
- Multi-party payout invariant: `multi_party_payout::settle` rejects any `(op_id, epoch)` replay; weights must sum to exactly `BPS_FULL = 10_000`; no contributor may be the verifier; `Σ payout_units == total_units` with dust redistributed by descending weight then lexicographic id.
- Bootstrap subsidy invariant: dynamic rate × `score_delta` × multiplier; three-condition exit (`NaturalDeath | AdoptionReached | CeilingReached`); max 2000-epoch ceiling; max 3 claims/contributor/epoch; min `score_delta` 0.1 (Wave 4).
- Anti-gaming rate limit: ≤ 3 contributor subsidy claims per epoch in `BootstrapSubsidyLedger::claim_contributor_subsidy()`; min `score_delta` 0.1.
- Funder market-value redemption: `PoolShareRegistry::redeem()` returns `max(invested_units, shares × current_share_price) + paid_yield`.
- Mint-side vesting invariant: UCR via acceptance-reward paths vests linearly over `MintVestingConfig::vest_epochs` for redemption only; borrows ungated.
- D5 vesting scope invariant: `mint_vesting::check_vesting_scope` + `record_mint_scoped` reject `EconomyScope::MetaOnly` — MetaOnly claims never create a vesting position.
- Redemption tranche invariant: all redemption flows through `RedemptionQueue::advance_epoch`; per-epoch ≤ `RedemptionQueueConfig::max_units_per_epoch`.
- Subsidy backing invariant: bootstrap subsidies refused when `FundingRegistry::check_backing_invariant` fails.
- D4 subsidy scope invariant: `bootstrap_subsidy::check_subsidy_scope` + `claim_contributor_subsidy_scoped` reject `EconomyScope::MetaOnly` before any backing or pool check — genesis pool subsidises Required claims only.
- Treasury breaker invariant: `TreasuryBreaker::record_epoch` runs once per epoch at cycle tail; `true` emits `EmergencyProposal::FreezeMinting`.
- D7 treasury breaker scope invariant: `TreasuryBreaker::record_epoch_scoped` no-ops on `EconomyScope::MetaOnly` — free-rail flow never enters the breaker.
- Sub-pool separation invariant: `SubPoolRegistry` splits reserve per `SubPoolConfig`; yield draws from Yield then Insurance; Operations is never touched by yield flow.
- Drift observability invariant (Drift #I): every `DriftBondLedger::post` and `resolve` call increments the ledger-owned `DriftMetrics`; counters + bps histogram are lock-free `AtomicU64`s with fixed buckets `[99, 499, 999, 2_499, 4_999, 9_999, u32::MAX]`; no float, no wall clock — snapshot via `metrics().snapshot()`.
- Drift conformance + replay-determinism invariant (Drift #J): `tests/drift_conformance.rs` loads `urace-conformance/vectors/drift/drift.json` directly (no crate dep — keeps the harness invariant) and asserts each vector against `DriftBondLedger`; a 32-case proptest replays random op sequences on two independent ledgers and requires byte-identical metrics snapshots + bond states.

## Pitfalls
- No dependency on `urace-ledger` engine — keep it that way; this crate owns constants and arithmetic only.
- Flat 0.1 UCR bootstrap subsidy is obsolete — use the dynamic path.
- `treasury_breaker.record_epoch` is once per epoch at cycle tail; do not call mid-cycle.
