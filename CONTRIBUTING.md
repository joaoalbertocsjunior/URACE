# Contributing to URACE

## Navigation

| I want to… | Go to |
|-----------|-------|
| Set up and run tests | [Quick Start](#quick-start) |
| Run only fast tests | [Test Profiles](#test-profiles) |
| Add a new command | [Adding a New Command](#adding-a-new-command) |
| Update a cross-cutting protocol constant | [Protocol Single Source of Truth](#protocol-single-source-of-truth) |
| Understand the spec invariant | [§62z](#spec-evolution-invariant-62z) |
| Submit a PR | [Branch and PR Conventions](#branch-and-pr-conventions) |
| Report a security issue | [Security Issues](#security-issues) |

---

## Quick Start

```sh
git clone https://github.com/joaoalbertocsjunior/URACE.git
cd URACE/core
cargo build -j1
cargo test --lib -j1       # fast unit tests
cargo test --workspace -j1 # full suite
```

Use `bash scripts/dev-setup.sh` to verify your environment before submitting a PR.

---

## Test Profiles

```sh
cd core

# Fast loop — unit tests only
cargo test --lib -j1

# Full workspace suite
cargo test --workspace -j1

# Authority gate only
cargo test -p urace-authority -j1

# Tier 1 smoke tests
cargo test -p urace --lib -- tier1_e2e_smoke -j1
cargo test -p urace --lib -- goal_lifecycle -j1

# 100-cycle stability smoke
cargo test -p urace -- safe_mode_100_cycle_simulation

# P2P integration (requires feature flag)
cargo test -p urace-p2p --features p2p_integration_test -- --test-threads=1
```

Always pass `-j1` — the build host is memory-constrained and OOMs without it.

All PRs must maintain or improve test coverage. No green CI = no merge.

---

## Spec Evolution Invariant (§62z)

**Spec describes only what the runtime implements.**

- Never add a doc section without a corresponding runtime implementation in the same PR.
- Never document a flag, command, or behavior that does not exist in the code.

---

## Branch and PR Conventions

- Branch from `main`.
- One logical change per PR.
- PR title: `type: short description` where type is `feat`, `fix`, `docs`, `refactor`, `test`, `chore`.
- Link related issues with `Closes #N`.

---

## DCO Sign-Off (Required)

All commits must include a Developer Certificate of Origin sign-off:

```sh
git commit -s -m "feat: your change"
```

PRs without DCO sign-off on every commit will not be merged.

---

## Commit Message Format

```
type: short imperative summary (≤72 chars)

Optional body. Explain why, not what.

Signed-off-by: Your Name <email@example.com>
```

---

## Protocol Single Source of Truth

URACE uses a **domain-crate ownership** pattern: each cross-cutting protocol constant lives in its authoritative crate. All other code imports from that crate — never duplicates the value.

### Where constants live

| Concern | Authoritative crate | Key items |
|---------|---------------------|-----------|
| Token unit | `urace-ledger` | `UNIT = 100_000_000`, `BASE_CAP_UNITS`, `mint_per_adoption()` |
| Protocol version | `urace-authority::policy_store` | `SCHEMA`, `PROTOCOL_VERSION` |
| Quality thresholds | `urace-economics` | score delta thresholds, `quality_gate_pass()` |
| Config tunables | `urace-config` | all operator-configurable values |
| MIME / content policy | `urace-authority` | `NETWORK_MIME_POLICY`, `is_network_allowed()` |
| CLI dispatch | `urace` (binary) | `_KNOWN_TOP_COMMANDS`, `main()` |

### NETWORK_* vs configurable constants

| Prefix | Meaning |
|--------|---------|
| `NETWORK_*` | Network-enforced — all nodes must agree; never overridden by user config |
| _(no prefix)_ | User-configurable default — can be changed via `urace-config` |

**To relax a network-enforced rule:** update the `NETWORK_*` constant in its authoritative crate — one line. All protocol gates pick it up automatically via their accessor. No grep-and-replace needed.

### What should NOT be in a central hub

Configuration defaults, CLI parsers, test fixtures, and operational state each live in their domain crate. A central constants file would create circular dependency risk.

---

## Codebase Layer Map

| Layer | Crate | Key files |
|-------|-------|-----------|
| Identity / crypto | `urace-identity`, `urace-crypto` | `key_lifecycle.rs`, `crypto_wallet.rs` |
| Ledger / financial | `urace-ledger` | `journal.rs`, `credit_ledger.rs` |
| Authority | `urace-authority` | `authority.rs`, `governance_guard.rs` |
| P2P / network | `urace-p2p`, `urace-p2p-analysis` | `kademlia.rs`, `sybil_gate.rs`, `cartel_guard.rs` |
| Execution | `urace-executor` | `lib.rs` (Executor trait, adapter zoo, HybridAIAgentRouter) |
| Cost / economics | `urace-cost`, `urace-economics` | `cost_tracker.rs`, `cost_model.rs` |
| Settlement | `urace-settlement` | `settlement_manager.rs`, `config_guard.rs` |
| Config | `urace-config` | unified tunables |
| Runtime loop | `urace` | `runtime_loop.rs` |
| MCP server | `urace-mcp` | `server.rs`, `tools.rs` — gated by `mcp` Cargo feature |
| Adapters | `urace-adapters` | Cedar, OPA, SPIFFE, Sigstore, Temporal — all off by default |

---

## Hard Invariants

**Authority gate is mandatory.** Every operation resolves through `urace_authority::resolve()` or `resolve_with_budget()`. Never call executor dispatch without an `AUTONOMOUSLY_AUTHORIZED` outcome. Reserved phrases (`override authority`, `bypass authority`, `ignore authority`) trigger rejection at `GovernanceGuard`.

**Append-only ledger.** Rows in JSONL ledger files are never deleted or mutated after write. All writes go through HMAC-chained append in `journal.rs`.

**Mint gate.** UCR tokens mint only when `score_delta > 0`. Never call the mint path without a passing APS score.

**RegistrationTimeLock.** Call `CartelGuard::register_chunk()` on registration and `withdraw_chunk()` on withdrawal. Omitting either reopens a timing evasion.

**Settlement fingerprint.** `SettlementConfigGuard` persists a hash of the active rail; a mismatch on startup is fatal. Never auto-delete the fingerprint file in code.

**No silent swallowing.** Bare `unwrap()` / `expect()` without context is forbidden in financial, signing, and authority paths. Failures must surface.

---

## Adding a New Command

1. Add handler in `core/crates/urace/src/cli/` and register it in the top-level dispatcher.
2. Add an entry to `docs/users/cli.md` in the same PR (§62z).
3. Add at least one test in the `urace` crate or the relevant sub-crate.

---

## PR Checklist

- [ ] Implement and document in the same PR (§62z)
- [ ] All constants from their single source-of-truth crate — no duplication
- [ ] `assert_sandbox_active()` guard on any new ledger admission path that calls the executor
- [ ] `CartelGuard::register_chunk()` / `withdraw_chunk()` on any new bundle registration / withdrawal path
- [ ] `cargo test --workspace -j1` passes locally before opening PR
- [ ] New behavior covered by at least one test

---

## Ecosystem Contributions

UI-layer tools (IDE plugins, dashboards) build against the [urace-rpc-v1 socket contract](docs/power-users/urace-rpc-v1.md) — not against URACE internals. New RPC methods or export formats: implement in runtime first (§62z), then document.

---

## Security Issues

Do not open a public issue. See [SECURITY.md](SECURITY.md).

---

## License

By contributing you agree your work is licensed under the applicable project license:
- Code contributions: [Apache 2.0](LICENSES/Apache-2.0.txt)
- Specification contributions: [CSL 1.0](LICENSES/CSL-1.0.txt)
