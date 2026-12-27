# URACE — Claude Code Instructions

## Project snapshot

URACE is a governance-first P2P runtime for autonomous product improvement via AI agents (executors). Peers mint, list, and borrow verified software features on a P2P ledger; borrow cost is a small fraction of calling an executor directly.

- **Language**: Rust — 44-crate workspace under `core/crates/` (also reachable via `impl/crates/` — see `LAYOUT.md`)
- **Entry point**: `core/crates/urace/src/main.rs` → `runtime_loop.rs`
- **State files** (gitignored — never commit): `state/state.json`, `exchange/config.json`, `exchange/audit.json`
- **Repository layout (Phase 10a)**: three normative top-level pointers — `/spec` → `docs/spec`, `/impl` → `core`, `/conformance` → `core/crates/urace-conformance`. See `LAYOUT.md`.

## Build & test

```sh
cd core
cargo build -j1
cargo test --lib -j1
```

Always use `-j1` to prevent OOM. Always delegate `cargo build`/`cargo test` to the Agent tool — never inline Bash.

## Hard invariants

**§62z** — Never document a feature without implementing it in the same PR. Never add a doc section for a flag, command, or behavior that does not exist in the code.

**Test hygiene — sub-linear ALWAYS** — Every new test must have sub-linear runtime and sub-linear growth relative to code; linear is only acceptable when sub-linear is provably impossible for the behavior under test. Enforced by `urace-executor::TestGrowthGate` (tolerance 1.2, min_loc_delta 10). Existing tests are grandfathered; the rule binds all NEW tests.

**Authority boundary** — All execution paths go through `urace-authority`. The reserved phrases `override authority`, `bypass authority`, `ignore authority` trigger rejection at the `GovernanceGuard`. Never route around `resolve()` / `resolve_with_budget()`.

**Mint gate** — `score_delta > 0` is enforced before any UCR token mint. Never call the mint path without a passing APS score.

**Single source of truth** — Every cross-cutting constant lives in its authoritative crate. Never duplicate a protocol constant; always import from the owner. See `CONTRIBUTING.md` for the ownership table.

**UNIT** — Base token unit is `100_000_000` (10^8 UCR). Never hardcode a different scale.

**Two-phase upgrade** — Launcher validates candidate before activation. Exit 75 = re-validate; exit 76 = one retry. Never skip validation.

**PDP/PEP boundary** — All operations pass through `AuthorizationPipeline` in `urace-authority/src/pdp.rs`; PEPs enforce decisions at every trust boundary (Wave 4).

**Delegation attenuation** — `child ⊆ parent` enforced in `delegation_credential.rs::check_attenuation`. Never grant a child capability absent from the parent (Wave 7).

**Economic separation of duties** — A contributor must not verify their own claim; enforced in `urace-economics/src/duties.rs::check_contributor_not_verifier` (Wave 9).

**Composition authority invariant** — Composition cannot amplify authority scope — a composed capability's authority must be ⊆ union of constituent fragment authorities. Enforced in `urace-exchange/src/composition.rs::check_authority_amplification`.

**Evidence grade invariant** — No E0 claim satisfies E3+ acceptance. Evidence grade is part of QualityScorer input; unverified (E0) claims score 0.0 after discount.

**Gap-bridge invariant** — Executor gap-closing tasks are authority-gated same as any other execution — dispatched via the same AuthorizationPipeline path.

**Bootstrap subsidy invariant** — Bootstrap subsidy is dynamic (pool-relative rate × quality_score_delta × multiplier). Flat 0.1 UCR is obsolete. Three-condition exit enforced: NaturalDeath | AdoptionReached | CeilingReached. Max 2000-epoch ceiling. Anti-gaming: max 3 claims/contributor/epoch, min score_delta 0.1. Owned by `urace-economics/src/bootstrap_subsidy.rs`; governance params in `urace-config::BootstrapGovernanceConfig` (Wave 4).

**Multi-hop relay invariant** — Relay fee = 3%/N per hop; enforced via `RelayPath::hop_payouts()` in `urace-p2p/src/relay_incentive.rs`. Single-hop = 3% to that node. Never allocate the full 3% to a node in a multi-hop path (Wave 4).

**Settlement rail hierarchy** — EVM stablecoin (USDC) is the preferred settlement rail; 1 UCR base unit = 1 microUSDC. Lightning is bulk-only for amounts ≥ `PegConfig.lightning_bulk_threshold_units` (default 100_000_000 = 1 UCR). Configured in `urace-config::PegConfig` (Wave 4).

**Anti-gaming rate limit** — Maximum 3 contributor subsidy claims per epoch enforced in `BootstrapSubsidyLedger::claim_contributor_subsidy()`. Minimum score_delta 0.1 required. Never bypass these checks when calling the subsidy path (Wave 4).

**Funder market-value redemption** — `PoolShareRegistry::redeem()` returns `max(invested_units, shares × current_share_price) + paid_yield`. Never return only principal without computing market value first (Wave 4).

**Mint-side vesting invariant** — UCR minted via acceptance-reward paths vests linearly over `MintVestingConfig::vest_epochs` for redemption purposes only. Borrows are not gated. Owned by `urace-economics/src/mint_vesting.rs::MintVestingLedger`.

**Redemption tranche invariant** — All redemption (share + UCR→USDC) flows through `RedemptionQueue::advance_epoch`. Service order: `GenesisFloor → StandardFloor → Contributor (pro-rata)`. Per-epoch throughput ≤ `RedemptionQueueConfig::max_units_per_epoch`.

**Subsidy backing invariant** — Bootstrap subsidies cannot be claimed when `FundingRegistry::check_backing_invariant(peg_rate, reserve_ratio)` fails. Enforced in `BootstrapSubsidyLedger::claim_*`. Owned by `urace-economics/src/bootstrap_subsidy.rs`.

**Treasury breaker invariant** — `TreasuryBreaker::record_epoch` runs once per epoch at cycle tail. A `true` return emits `EmergencyProposal::FreezeMinting`. Owned by `urace-economics/src/treasury_breaker.rs`.

**Composed cartel+sybil invariant** — `composed_vector::composed_cartel_check` denies verifier grades whose joined sybil-count and scope-pinned cartel weight both breach floors. `VerifierRewardLedger::record_grade` enforces at admission; denials emit `AuditKind::VerifierGradeDenied` via `composed_cartel_denial_event`. Owned by `urace-economics/src/{composed_vector,verifier_reward}.rs` (H9/H11/H13).

**Scope-pinned cartel graph invariant** — `ScopedCollusionGraph` carries one `CollusionGraph` per rail; `ScopeCollateralRegistry::deposit` refuses `MetaOnly`; `slash` is a no-op on `MetaOnly`. Cross-rail cartel inheritance is impossible by construction. Owned by `urace-economics/src/scoped_cartel.rs` (H10).

**Per-scope policy invariant** — `scope_policy::{slash_rate_bps, subnet_admission_window_cap, vote_dampening_cluster_cap_bps}` return per-scope tunables; Required is strictly stricter than MetaOnly on all three axes. Owned by `urace-economics/src/scope_policy.rs` (H12).

**Scope-aware subnet admission invariant** — `SybilGate::check_and_record_with_cap(peer_addr, now, cap)` is the scope-aware admission entry point; callers pass `scope_policy::subnet_admission_window_cap(scope)`. Legacy `check_and_record` wraps the default cap. Owned by `urace-p2p/src/sybil_gate.rs` (H14).

**Slash audit emission invariant** — `verifier_slashed_event(verifier_id, seized_units, actual_grade)` returns `AuditEvent{kind=VerifierSlashed, actor=verifier_id, scope=Required}`. Scope pinned to Required (MetaOnly never slashes UCR). Callers append after a successful `slash_wrong_grade`. Owned by `urace-economics/src/verifier_reward.rs` (H17).

**Burn-on-redemption invariant** — Every UCR→USDC redemption is paired with a `BurnOnRedemptionLedger::burn` and a `TokenLedger::total_supply` decrement. Supply and outstanding USDC claims never diverge. Owned by `urace-ledger/src/burn_on_redemption.rs`.

**Automatic emergency dispatch invariant** — Treasury-level breaker trips emit `EmergencyProposal::FreezeMinting` under reserved `AUTO_PROPOSER_ID`. PDP restricts this proposer to `FreezeMinting` and `HaltProtocol` only. Owned by `urace-governance/src/emergency_dispatch.rs`.

**Epoch anchor invariant** — Epoch advancement anchors on Bitcoin block height. Dead-man force-advance after `max_wall_seconds_per_epoch` (default 14_400 s) prevents gridlock. Epoch counters never regress. Owned by `urace-governance/src/epoch_anchor.rs`.

**Custody signer-set governance invariant** — Hot-multisig signer changes require `peg_change_timelock_epochs` timelock and threshold ≤ signer count after every change. Owned by `urace-governance/src/custody_governance.rs`.

**Lightning dormancy invariant** — Lightning settlement is behind the `lightning` cargo feature and disabled by default. Re-enabling requires both the feature flag and a governance proposal. Default build must never resolve a path through `managed_lightning`.

**Cold reserve immutability invariant** — `UraceColdReserve.sol` principal flow is immutable and non-upgradable. Only views are upgradable via `UraceColdReserveViewProxy`. USDC is the sole accepted asset; address fixed at deploy time.

**Reconciliation cadence invariant** — `CustodyReconciler::reconcile` runs ≤ once per epoch. Rebalance actions are idempotent against in-flight schedules. Owned by `urace-settlement/src/custody_reconciliation.rs`.

**Reserve transparency invariant** — Dashboard at `/reserve` and `/reserve.json` is public, unauthenticated, uncached. `/proof-of-reserves/*` serves atomic daily reports. Owned by `urace-web/src/routes/reserve.rs`.

**Sub-pool separation invariant** — `SubPoolRegistry` splits reserve into Operations / Insurance / Yield per `SubPoolConfig`. Yield payouts draw from Yield then Insurance; Operations is never touched by yield flow. Owned by `urace-economics/src/sub_pools.rs`.

**Bicameral upgrade invariant** — Upgrade activation requires both governance approval (`GovernanceVoteGate::require_approved`) AND equity ratification for `EconomicsTouching`/`Constitutional` scopes (`EquityVetoRegistry::is_blocked`). `SecurityHotfix` bypasses the governance gate only; equity veto still applies. Canary shadow-shard runs for any candidate with `canary_epochs` set before the A/B pointer flips. Owned by `urace-upgrade/src/launcher.rs`.

**FairQuote 17-axis parity invariant** — Every borrow quote is qualified by a `FairQuote` whose 17 axes compose into a deterministic integer-basis-point price in `[base_price_ucr / 2, base_price_ucr × 2]`. No `f64` on the canonical quote path. Per-axis delta clamped to `[-2_000, +4_000]` bps; aggregate clamped to `[-5_000, +10_000]` bps. `FairQuote::validate()` fails-closed on schema mismatch, `DeprecationState::Force`, or any range violation. Owned by `urace-exchange/src/fair_quote.rs`.

**Borrow quality + savings guarantee invariant** — For every borrow quote, `urace_borrow_quality(set) >= executor_direct_quality` AND `urace_borrow_cost(set) < executor_direct_cost`. `check_quality_and_savings()` enforces both; either sign-flip rejects with a specific error (`QualityRegression`, `CostNonSaving`, `ZeroReference`, `InvalidQuote`). The market never returns a strictly-worse alternative to calling the executor directly. Owned by `urace-exchange/src/borrow_quality_gate.rs`.

## Crate ownership (key modules)

| Crate | Owns |
|-------|------|
| `urace-authority` | Governance gate, authority resolution, fleet policy |
| `urace-ledger` | HMAC-chained ledger, UNIT constant |
| `urace-executor` | `Executor` trait, `ClaudeAgentAdapter`, `CodexAdapter`, `HybridAIAgentRouter` |
| `urace-p2p` | Kademlia DHT, gossip, sybil collateral |
| `urace-settlement` | Lightning + EVM settlement rails |
| `urace-economics` | `AcceptanceRewardEngine`, cost model, mint logic |
| `urace-adapters` | Adapter zoo (Cedar, OPA, OpenHands, SPIFFE, etc.) |
| `urace-config` | Unified config crate — single source for all tunables |

## Commit discipline

- One logical change per PR.
- Title format: `type: short description` (feat / fix / docs / refactor / test / chore).
- DCO sign-off on every commit: `git commit -s`.
- Never push without explicit per-turn user approval.

## What not to do

- Do not add error handling for scenarios that cannot happen in this codebase.
- Do not introduce Python — the runtime is fully ported to Rust.
- Do not add comments that restate what the code already says.
- Do not use `run_in_background` for `cargo test`.
