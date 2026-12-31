# 04 — Economics, Settlement, Treasury — DRAFT

Normative source: `core/crates/urace-economics/`, `core/crates/urace-settlement/`, `core/crates/urace-cost/`, `core/crates/urace-ledger/`.

## 4.1 UNIT

```
UNIT = 100_000_000   // 10^8 micro-units per 1 UCR
```

No alternate scale. Single owner: `urace-ledger`. Every other crate that needs the constant re-asserts it with a reference comment.

## 4.2 Mint gate

Every UCR mint **MUST** gate on `score_delta > 0`. No exception. Enforcement site: `AcceptanceRewardEngine`.

## 4.3 Bootstrap subsidy

Dynamic rate × `score_delta` × multiplier. Flat 0.1 UCR is obsolete. Exit conditions: `NaturalDeath | AdoptionReached | CeilingReached`. Ceiling = 2 000 epochs. Max 3 claims per contributor per epoch. Minimum `score_delta` = 0.1. Enforcement: `urace-economics/src/bootstrap_subsidy.rs`.

## 4.4 Subsidy backing

A subsidy claim **MUST** be refused when `FundingRegistry::check_backing_invariant` fails.

## 4.5 Anti-gaming rate limit

≤ 3 contributor subsidy claims per epoch. Minimum `score_delta` 0.1.

## 4.6 Vesting

Acceptance-reward UCR **MUST** vest linearly over `MintVestingConfig::vest_epochs` for redemption. Borrows are ungated.

## 4.7 Redemption tranche

All UCR → USDC redemption **MUST** proceed via `RedemptionQueue::advance_epoch` in order `GenesisFloor → StandardFloor → Contributor (pro-rata)`. Per-epoch volume **MUST** be ≤ `max_units_per_epoch`.

## 4.8 Burn-on-redemption

Every UCR → USDC redemption **MUST** pair with `BurnOnRedemptionLedger::burn` and a `TokenLedger::total_supply` decrement. Idempotent by `(op_id, epoch)`.

## 4.9 Funder market-value redemption

```
PoolShareRegistry::redeem() = max(invested_units, shares × share_price) + paid_yield
```

## 4.10 Multi-hop relay fee

Fee = 3% / N per hop via `RelayPath::hop_payouts()`. N = hop count. Rounding remainder routes deterministically to treasury.

## 4.11 Settlement rail hierarchy

EVM / USDC primary. 1 UCR = 1 µUSDC. Lightning for bulk ≥ `PegConfig.lightning_bulk_threshold_units` (default 10⁸). Rail selection is deterministic per amount; no operator discretion.

## 4.12 Lightning dormancy

`lightning` feature-gated and governance-approved re-enable required. The default build **MUST NOT** resolve `managed_lightning`.

## 4.13 Cold reserve immutability

`UraceColdReserve.sol` principal flow **MUST** remain immutable. Views are upgradable via `UraceColdReserveViewProxy`. USDC-only. Fixed address.

## 4.14 Custody signer-set governance

Hot-multisig changes **MUST** require `peg_change_timelock_epochs` and the threshold **MUST** satisfy `threshold ≤ signer count`.

## 4.15 Reconciliation cadence

`CustodyReconciler::reconcile` **MUST** run at most once per epoch. Actions **MUST** be idempotent against in-flight schedules.

## 4.16 Reserve transparency

`/reserve` and `/reserve.json` **MUST** be public and uncached. `/proof-of-reserves/*` **MUST** publish atomically per day.

## 4.17 Treasury breaker

`TreasuryBreaker::record_epoch` **MUST** fire at most once per epoch at cycle tail. On trip, it **MUST** emit `EmergencyProposal::FreezeMinting` under the reserved `AUTO_PROPOSER_ID`. The PDP **MUST** restrict auto-proposer to `FreezeMinting` and `HaltProtocol` only.

## 4.18 Sub-pool separation

Operations / Insurance / Yield per `SubPoolConfig`. Yield draws Yield → Insurance. Operations is untouched.

## 4.19 Multi-party payout (Rule F, Phase 7)

```
BorrowPayoutSplit {
    creator_reward_bp: 8500,
    broker_share_bp:    300,
    content_relay_bp:   300,
    task_relay_bp:      300,
    treasury_bp:        600,  // Σ = 10000
}
```

Defaults tunable in `urace-config`. Basis points **MUST** sum to 10000.

Abuse mitigations (F1–F5):

- **F1 Sybil broker**: broker peers **MUST** pass `urace-p2p::sybil_collateral`; per-broker collateral; diverse peer-ID distribution; weighted selection by independent attestation.
- **F2 Broker + content collusion**: broker peer-set ⊥ content peer-set topologically; both parties post collateral; buyer-signed proof of delivery **MUST** precede payout release.
- **F3 Relay-hop inflation**: per-hop multisig receipt (not `signature_stub`); slashing on missing signature.
- **F4 Rounding dust**: `PayoutOrchestrator` invariant `Σ outputs == input`; remainder routes deterministically to treasury.
- **F5 Rail gaming**: rail selection deterministic per amount (USDC primary < `lightning_bulk_threshold_units` < Lightning); no operator discretion.

## 4.20 FairQuote 17-axis parity model (Parity #1)

Normative source: `urace-exchange/src/fair_quote.rs`.

Every borrow quote **MUST** be qualified by a `FairQuote` whose 17 axes compose into a deterministic integer-basis-point price. All arithmetic on the canonical quote path **MUST** be integer (no `f64`).

```
FAIR_QUOTE_SCHEMA_VERSION = 1
BPS_SCALE                 = 10_000      // 1.0×
MIN_AXIS_DELTA_BPS        = -2_000      // −20% per axis cap
MAX_AXIS_DELTA_BPS        =  4_000      // +40% per axis cap
MIN_TOTAL_DELTA_BPS       = -5_000      // −50% aggregate cap
MAX_TOTAL_DELTA_BPS       = 10_000      // +100% aggregate cap
```

The 17 axes:

1. `evidence_grade` (E0..E5) — proof class
2. `composition_depth` (0..) — DAG layer count
3. `economy_scope` (LocalOnly / P2POnly / Hybrid)
4. `settlement_rail` (EvmUsdc primary / LightningBulk secondary)
5. `relay_hops` — surcharge per hop, consistent with 3%/N rule
6. `mint_vesting_unvested_pct` (0..100) — unvested discount
7. `subsidy_phase` (PreBootstrap / PhaseIn / SteadyState / PhaseOut / Expired)
8. `drift_bond_state` (Unbonded / Bonded / Slashed / Released)
9. `anti_manip_floor_applied` (bool)
10. `executor_median_ceiling_applied` (bool)
11. `burn_supply_delta_bps` (signed)
12. `peg_rate_drift_bps` (signed; bounded ±5_000)
13. `equity_concentration_bps` (surcharge for concentrated equity)
14. `dust_redistribution_units` (discount)
15. `sybil_weight_bps` — stronger admission = lower price
16. `deprecation_state` (Active / Soft / Force) — Force **MUST** reject
17. `time_delta_epochs` — longer-held = higher quality

Priced output `MUST ∈ [base_price_ucr / 2, base_price_ucr × 2]`. `FairQuote::validate()` **MUST** fail-close on schema mismatch, `deprecation_state = Force`, or any range violation.

## 4.21 Borrow quality + savings guarantee (economic non-regression invariant)

Normative source: `urace-exchange/src/borrow_quality_gate.rs`.

For every borrow quote, both inequalities **MUST** hold against the executor-direct baseline `ExecutorDirectRef`:

```
urace_borrow_quality(set)  >=  executor_direct_quality
urace_borrow_cost(set)     <   executor_direct_cost
```

`check_quality_and_savings(&FairQuote, &ExecutorDirectRef) -> Result<QualitySavingsOutcome, QualityGateError>` enforces this at every quote site. The market **MUST** never return `Ok` for a quote that is strictly worse than calling the executor directly. Errors are specific: `QualityRegression`, `CostNonSaving`, `ZeroReference`, or `InvalidQuote(FairQuoteError)`.

Conformance vectors: `vectors/parity/parity.json` (20 vectors, one per axis + globals) and `vectors/borrow_guarantee/borrow_guarantee.json` (12 vectors covering parity, quality regression, cost non-saving, three-path equivalence, determinism).
