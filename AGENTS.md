# URACE — Agent Instructions (Codex / OpenHands / Claude Code)

## What this project is

URACE is a governance-first P2P runtime for autonomous product improvement via AI agents. Peers mint, list, and borrow verified software features on a P2P ledger. All autonomous changes must pass through the authority gate and the APS quality scorer before any UCR token is minted.

## Repository layout

```
core/crates/          Rust workspace — 44 crates (see docs/urace_crate_deps.md)
  urace/              Binary entry point (main.rs → runtime_loop.rs)
  urace-runtime/      Runtime loop library (extracted from binary)
  urace-authority/    Governance gate — ALL execution passes through here
  urace-executor/     Executor trait + adapter zoo (Claude, Codex, OpenHands)
  urace-ledger/       HMAC-chained ledger + UNIT constant
  urace-economics/    Mint, cost model, score decay, replacement challenges
  urace-p2p/          Kademlia DHT, gossip, sybil collateral
  urace-settlement/   Lightning + EVM settlement
  urace-config/       Unified config — single source for all tunables
  urace-adapters/     External integrations (Cedar, OPA, SPIFFE, in-toto…)
docs/                 Crate dep map, DAG, non-technical onboarding docs
exchange/             token_contract.json stub (identity files are gitignored)
```

## Build & test

```sh
cd core
cargo build -j1
cargo test --lib -j1                             # unit tests
cargo test --lib -j1                             # all lib tests (preferred)
cargo test -p urace-authority -j1               # authority gate only
cargo test -p urace -- safe_mode_100_cycle_simulation   # 100-cycle smoke
```

Always use `-j1` — the build host is memory-constrained.

## Hard rules — never violate

1. **Authority gate is mandatory.** Every operation resolves through `urace_authority::resolve()` or `resolve_with_budget()`. Never call executor dispatch without an `AUTONOMOUSLY_AUTHORIZED` outcome.

2. **§62z invariant.** Never document a feature that is not implemented. If you add a doc entry, the implementation must be in the same changeset.

3. **Mint gate.** UCR tokens mint only when `score_delta > 0`. Do not call the mint path without a passing APS score.

4. **Single source of truth.** Every protocol constant lives in one authoritative crate. Import from the owner — never duplicate.

   | Constant | Owner |
   |----------|-------|
   | `UNIT = 100_000_000` | `urace-ledger` |
   | `SCHEMA`, `PROTOCOL_VERSION` | `urace-p2p` / `urace-authority::policy_store` |
   | Quality thresholds | `urace-economics` |
   | Config tunables | `urace-config` |

5. **No Python.** The runtime is a full Rust port. Do not introduce Python files or scripts.

6. **State files are gitignored.** `state/state.json`, `exchange/config.json`, `exchange/audit.json` must never be committed.

## Executor integration

Executors implement the `Executor` trait in `urace-executor`. Adapters live in `urace-adapters`. Routing goes through `HybridAIAgentRouter`. Capability profiles and scope pins are enforced before dispatch — never skip them.

## Commit format

```
type: short imperative summary (≤72 chars)

Explain why, not what.

Signed-off-by: Name <email>
```

Types: `feat` / `fix` / `docs` / `refactor` / `test` / `chore`

DCO sign-off (`git commit -s`) is required on every commit.

## What good looks like

- A change closes one named gap from PROGRESS.md.
- `cargo test --lib -j1` passes before the PR is opened.
- No new protocol constants outside their authoritative crate.
- No documentation added without a corresponding implementation.
