# URACE

URACE is a P2P runtime for autonomous product improvement. AI agents recursively improve your codebase, then publish their results to a peer network. Future requests borrow from cached peer results instead of re-running the AI, making each improvement verifiably cheaper than a direct API call.

**→ [docs/QUICKSTART.md](docs/QUICKSTART.md) — running in 3 steps**

```sh
# Zero-config demo (no API key needed):
cd core && cargo build && cd ..
bash scripts/demo.sh
```

---

## Status

Pre-release. The governance kernel, P2P layer, improvement loop, and settlement rail are implemented and integration-tested. The full value chain (plan → execute → cache → borrow) is proven by CI. No live OpenHands endpoint is required for the demo path.

---

## §62z Authority Boundary

No automated path may take a qualifying action — spend, transfer, or create a goal —
without passing the §62z confirmation gate in `urace-authority::authority`. Reserved
phrases (`override authority`, `bypass authority`, `ignore authority`) trigger hard
rejection. All gate outcomes are one of four values: `AUTONOMOUSLY_AUTHORIZED`,
`DENIED`, `REQUIRES_AUTHORITATIVE_DECISION`, or `UNRESOLVED` (treated as DENIED).
Scopes `settlement` and `financial` require explicit `financial_operations` delegation
even under `Autonomy::Full`; they never use the Full-autonomy fast-path.

---

## Architecture

```
┌─────────────────────────────────────────────────────────────────────┐
│                        URACE Runtime                                │
│                                                                     │
│  ┌──────────────┐   ┌────────────────┐   ┌──────────────────────┐  │
│  │ Intent       │   │ Authority &    │   │ Lifecycle Engine     │  │
│  │ Resolver     │──▶│ Delegation     │──▶│ (continuous loop)    │  │
│  │              │   │ Engine (§62z)  │   │                      │  │
│  └──────────────┘   └────────────────┘   └──────────┬───────────┘  │
│                                                      │              │
│  ┌──────────────────────────────────────────────────▼───────────┐  │
│  │                   ExecutorAdapter (Tier 1)                   │  │
│  │  NativeBootstrapExecutor  |  OpenHandsAdapter (openhands ft) │  │
│  └──────────────────────────────────────────────────┬───────────┘  │
│                                                      │              │
│  ┌───────────────────┐   ┌──────────────────────────▼───────────┐  │
│  │ Evidence          │◀──│ ExecutionResult + artifact_hashes    │  │
│  │ Admissibility     │   └──────────────────────────────────────┘  │
│  │ Pipeline          │                                              │
│  └─────────┬─────────┘                                             │
│            │                                                        │
│  ┌─────────▼─────────┐   ┌──────────────────────────────────────┐  │
│  │ Reconciliation    │──▶│ AcceptedStateResolver                │  │
│  │ Engine (7 stages) │   │ (canonical AcceptedProductState)     │  │
│  └───────────────────┘   └──────────────────────────────────────┘  │
│                                                                     │
│  ┌──────────────────────────────────────────────────────────────┐  │
│  │ P2P Layer  |  Ledger  |  Settlement  |  Cost  |  MCP Server  │  │
│  └──────────────────────────────────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────────────┘
```

---

## Six Kernel Components

| Component | Crate | Role |
|---|---|---|
| Intent Resolver | `urace-goals` | Parses and validates operator-supplied intents |
| Authority & Delegation Engine | `urace-authority` | §62z gate; `GovernanceGuard` protects seven governance paths from autonomous modification |
| Lifecycle Engine | `urace` (`runtime_loop.rs`) | Drives the continuous improvement loop; wires all kernel stages |
| Evidence Admissibility Engine | `urace-qualification` | Classifies evidence by `SourceType`, rejects `ExecutorClaim`-only sets, enforces hash integrity and G-10 anti-collusion |
| Quality & Acceptance Engine | `urace-state` | `AcceptedStateResolver` enforces quality gate + admissibility guards before advancing canonical state |
| Cross-Executor Reconciliation Engine | `urace-governance` | 7-stage sequential check (Baseline → Authority → Artifact → Evidence → Intent → Resource → Acceptance); first failure short-circuits |

---

## Tier Stack

| Tier | Purpose | Status |
|---|---|---|
| Tier 1 — Native kernel | Six kernel components above, `NativeBootstrapExecutor`, P2P (Kademlia/mainline DHT), ledger, settlement, cost, MCP server | Implemented and unit-tested |
| Tier 2 — Optional adapters | `urace-adapters`: temporal, policy (Cedar/OPA), provenance (Sigstore), P2P transport, inference | Scaffolded; all no-op stubs; default features = none |
| Tier 3 — External services | Temporal, OpenBao, immudb, SPIRE, live Polygon RPC | Not wired; deferred to Sprint 3+ |

---

## Quickstart

See **[docs/QUICKSTART.md](docs/QUICKSTART.md)** for the full 3-step guide.

```sh
# Quick build + demo:
cd core && cargo build && cd ..
bash scripts/demo.sh

# Full workspace tests (no external services required):
cd core && cargo test
```

---

## Known Limitations

- No live OpenHands endpoint integration. `OpenHandsAdapter` compiles only with
  `--features openhands` and requires a running OpenHands Agent Server. The mock
  server (`mock_openhands_server.rs`) is test-only.
- Tier 2/3 adapters (`urace-adapters`) are no-op stubs. Temporal lifecycle durability,
  Cedar/OPA policy enforcement, Sigstore bundle cryptographic verification, and
  SPIFFE/SPIRE workload identity are not operational.
- EVM settlement is a stub — no live Polygon RPC by default.
- `GovernanceGuard::check_path()` signature verification is stubbed; Ed25519
  verification via `urace-crypto` is wired in Phase 3.
- Cross-node distributed sybil resistance requires a live DHT-backed shared subnet
  registry (structural fix deferred; collateral-staking deterrent is in place).

---

## Security Gaps

### Open — economic deterrent applied; structural fix requires live network

| Gap | Location | Deterrent |
|---|---|---|
| Cross-node distributed sybil | `sybil_gate.rs` | Collateral-gated admission |
| Peer cap circumvention | `credit_ledger.rs` | Collateral staking |

### Closed

| Gap | Location | How closed |
|---|---|---|
| Cartel timing evasion | `cartel_guard.rs` | `RegistrationTimeLock` (300 s) |
| Settlement rail substitution | `settlement_manager.rs` | §62z gate + `SettlementConfigGuard` fingerprint |
| EVM nonce=0 footgun | `evm.rs` | Explicit `nonce`/`chain_id`/`gas_price_gwei` params |
| Fake savings baseline | `cost_tracker.rs` | Baseline from compiled pricing table |
| Non-Linux sandbox silent skip | `lib.rs` | `assert_sandbox_active()` guard |
| Journal integrity | `state_reader.rs` | `seq_monotonic` gap detection |
| MCP tools missing per-tool §62z scope | `urace-mcp/src/server.rs` | `authority_scope_for_tool()` per tool |

---

## Economics

`UNIT = 10^8 UCR`. Peer cap: 50 UNIT per peer_id. Mint on qualified acceptance only
(`score_delta > 0`). Up to ~50% cost savings under P2P cache-optimal conditions
(60–75% cache hit rate); savings require P2P routing. Tokens earned internally are
non-transferable until a settlement rail is configured.

**Feature Economy**: Capabilities are fragmented across DHT nodes; reconstruction
requires equity acquisition. See [Feature Economy](docs/FEATURE_ECONOMY.md).

---

## License

Code: [Apache 2.0](LICENSES/Apache-2.0.txt) · Spec: [CSL 1.0](LICENSES/CSL-1.0.txt)
