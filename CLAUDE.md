# URACE — Claude Code Session Guide

Governance-first P2P runtime for autonomous product improvement via AI executors.
NOT a coding agent, LLM framework, workflow engine, IAM system, or sandbox.

> **Note:** The Python runtime (`runtime/urace/`) was removed in commit 1236e5f (2026-11-24).
> The entire active codebase is now Rust in `core/crates/`. All Python file references below have
> been replaced with their Rust equivalents.

## Repository layout

| Path | Contents |
|---|---|
| `core/crates/` | All Rust crates — one crate per layer |
| `core/crates/urace/` | Main binary + runtime loop (`src/main.rs`, `src/runtime_loop.rs`) |
| `exchange/` | Feature ledger (1 400+ JSONL) + EVM token contract stub |
| `docs/` | Spec, economy, security model |

## Layer map

| Layer | Crate | Key files | Invariants |
|---|---|---|---|
| Identity / crypto | `urace-identity`, `urace-crypto` | `key_lifecycle.rs` `crypto_wallet.rs` | Keys persist via AES-GCM encrypted export; 90-day rotation policy enforced |
| Ledger / financial | `urace-ledger` | `journal.rs` `credit_ledger.rs` `ledger_reputation.rs` | Append-only, HMAC-SHA256 chain, epoch anchors, atomic writes only |
| Authority | `urace-authority` | `authority.rs` | §62z — reserved phrases always rejected; scope delegation; HighValue time-lock |
| P2P / network | `urace-p2p`, `urace-p2p-analysis` | `kademlia.rs` `cartel_guard.rs` `sybil_gate.rs` `replay_guard.rs` `peer_task_router.rs` | Real UDP Kademlia DHT; subnet diversity M22; sybil gate M25 |
| Execution | `urace-executor` | `lib.rs` `seccomp.rs` | Real BPF seccomp filter; GrantValidator ledger check; no credential leak |
| Cost / economics | `urace-cost`, `urace-benchmarking` | `cost_tracker.rs` `cost_model.rs` `cost_savings.rs` | Per-call USD tracking; baseline comparator; savings floor 30% (mock), real data via savings_history.jsonl |
| Settlement | `urace-settlement` | `settlement_manager.rs` | Rail priority: managed_lightning → evm → none. **Rails require env vars** (see below) |
| Work market | `urace-work` | `work_market.rs` | PriceAttestation M18; bid selection; governance gate |
| Runtime loop | `urace` | `runtime_loop.rs` `config.rs` | Poll sources → dispatch work → improvement step → mint → settle |

## Build and test

```sh
cd core
cargo build                              # build all crates
cargo test -p urace --                  # fast unit tests for main runtime
cargo test                              # full workspace test suite
```

Never use `run_in_background` for cargo test — output must stream synchronously.

## Settlement rails

Settlement is wired into `handle_mint_signal()` via `maybe_auto_settle()`. Default is `managed_lightning`,
which falls back to internal UCR accounting when no Lightning API key is found.

| Rail | Env vars required | Behavior without keys |
|---|---|---|
| `managed_lightning` (default) | `STRIKE_API_KEY` or `VOLTAGE_API_KEY` | Falls back to internal-only |
| `evm` | `evm_rpc_url` + `evm_contract_address` in config | Returns `rpc_error` |
| `none` | — | Tokens accumulate internally only |

**Tokens earned internally are non-transferable until a settlement rail is configured.**

## Hard invariants (apply to every file)

- **§62z / Authority boundary** — no automated path takes a qualifying action (spend, transfer, goal creation) without a confirmation gate. `urace-authority::authority` owns this. Reserved phrases (`override authority`, `bypass authority`, `ignore authority`) trigger hard rejection. Outcomes: `AUTONOMOUSLY_AUTHORIZED` / `DENIED` / `REQUIRES_AUTHORITATIVE_DECISION` / `UNRESOLVED` (treat as DENIED).
- **Append-only ledger** — rows in `*_journal*` / `*_ledger*` JSONL files are never deleted or mutated after write. All writes via HMAC-chained append in `journal.rs`.
- **No silent swallowing** — bare `unwrap()` / `expect()` without context is forbidden in financial, signing, and authority paths. Failures must surface.
- **No secrets in source** — no hardcoded keys, tokens, or credentials anywhere.
- **State files are gitignored** — never commit `state/state.json`, `state/*.jsonl`, `*.key`.
- **Implement = document same PR** — never document a feature not implemented in the same change. Constants from a single source-of-truth module.

## Token economics

`UNIT = 10^8 UCR`. Peer cap: 50 UNIT. Mint on qualified acceptance only (`score_delta > 0`).
EVM settlement is a stub — `evm.rs` has no live Polygon RPC by default.

## Cost savings claim

URACE achieves up to ~50% savings under cache-optimal conditions (60–75% cache hit rate on input tokens),
measured by `urace-benchmarking::cost_savings`. Real per-call savings are recorded in
`state/savings_history.jsonl` and can be replayed via `load_real_savings_from_history()`.
The 30% floor is the CI-enforced minimum on model-formula data; actual savings depend on workload cache behaviour.

## Two-phase upgrade

Exit code 75 = re-validate, 76 = one retry. Never bypass the validation path in `launcher.rs`.

## Known security gaps (future milestones)

| Gap | Location | Required fix |
|-----|----------|--------------|
| Cross-node distributed sybil | `sybil_gate.rs` | DHT-backed shared subnet admission registry |
| Peer cap circumvention (N identities) | `credit_ledger.rs` | Sybil-resistant identity layer |
| Cartel timing evasion (register/withdraw) | `cartel_guard.rs` | Real-time prevention (time-locked registrations) |
| Settlement rail substitution | `settlement_manager.rs` | Governance-controlled config (quorum-gated) |
