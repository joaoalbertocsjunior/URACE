# URACE — Claude Code Instructions

## Project snapshot

URACE is a governance-first P2P runtime for autonomous product improvement via AI agents (executors). Peers mint, list, and borrow verified software features on a P2P ledger; borrow cost is a small fraction of calling an executor directly.

- **Language**: Rust — 35-crate workspace under `core/crates/`
- **Entry point**: `core/crates/urace/src/main.rs` → `runtime_loop.rs`
- **State files** (gitignored — never commit): `state/state.json`, `exchange/config.json`, `exchange/audit.json`

## Build & test

```sh
cd core
cargo build -j1
cargo test --lib -j1
```

Always use `-j1` to prevent OOM. Always delegate `cargo build`/`cargo test` to the Agent tool — never inline Bash.

## Hard invariants

**§62z** — Never document a feature without implementing it in the same PR. Never add a doc section for a flag, command, or behavior that does not exist in the code.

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
