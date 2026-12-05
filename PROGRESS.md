# URACE Sprint Progress

Tracks all sprints, goals, and completion. Updated each sprint cycle.

---

## Completed Sprints

| Sprint | Date | Title | Status |
|--------|------|-------|--------|
| 1  | 2026-12-04 | Governance kernel hardening — §62z, HMAC ledger, P2P, MCP | ✅ Done |
| 2  | 2026-12-04 | Execution loop closure — qualification, cost model, seccomp, settlement rails | ✅ Done |
| 3  | 2026-12-04 | Persistent state + quality scoring — AcceptedStateStore, HeuristicQualityScorer, reconciliation | ✅ Done |
| 4  | 2026-12-04 | UCR economy activation — AcceptanceRewardEngine, GovernanceKernel G-01→G-11 complete | ✅ Done |
| 5  | 2026-12-04 | Runtime loop integration | ✅ Done |
| 6  | 2026-12-04 | OpenHands integration | ✅ Done |
| 7  | 2026-12-04 | UCR mint cycle closure + operator CLI | ✅ Done |
| 8  | 2026-12-04 | State durability + auto-goals + observability | ✅ Done |
| 9  | 2026-12-04 | Goal completion + cost tracking | ✅ Done |
| 10 | 2026-12-04 | Cold-start mint confirm + doctor | ✅ Done |
| 11 | 2026-12-04 | Goal CLI + stale task GC | ✅ Done |
| 12 | 2026-12-04 | GoalStore replay + lint | ✅ Done |
| 13 | 2026-12-04 | Stuck goal recovery | ✅ Done |
| 14 | 2026-12-04 | Pending-only derivation status | ✅ Done |
| 15 | 2026-12-04 | Multi-goal rotation + stub gate | ✅ Done |
| 16 | 2026-12-04 | Max concurrent tasks + stuck timeout | ✅ Done |
| 17 | 2026-12-04 | Goal lifecycle observability | ✅ Done |
| 18 | 2026-12-04 | Runtime loop governance wiring | ✅ Done |
| 19 | 2026-12-04 | P2P data fidelity | ✅ Done |
| 20 | 2026-12-04 | P2P reconciliation unlock | ✅ Done |
| 21 | 2026-12-04 | Governance guard dispatch admission | ✅ Done |
| 22 | 2026-12-04 | Governance token CLI | ✅ Done |
| 23 | 2026-12-04 | Operator keypair + token signing | ✅ Done |
| 24 | 2026-12-04 | Keypair rotation | ✅ Done |
| 25 | 2026-12-04 | Governance observability | ✅ Done |
| 26 | 2026-12-04 | Budget cap enforcement | ✅ Done |
| 27 | 2026-12-04 | Prove the loop | ✅ Done |
| 28 | 2026-12-04 | Harden quick wins | ✅ Done |
| 29 | 2026-12-04 | Lifecycle failure wiring | ✅ Done |
| 30 | 2026-12-04 | Financial accuracy | ✅ Done |
| 31 | 2026-12-05 | Design sprint — multi-peer attestation, Cedar/OPA, intent corpus | ✅ Done |
| 32 | 2026-12-05 | Intent safety — IntentCorpus, planner authority gate, mismatch detection | ✅ Done |
| 33 | 2026-12-05 | Attestation wire types + E2E test | ✅ Done |
| 34 | 2026-12-05 | OSS swap tier 1 — petgraph union-find, reqwest blocking | ✅ Done |
| 35 | 2026-12-05 | OSS swap tier 2 — governor GCRA rate limiter | ✅ Done |
| 36 | 2026-12-05 | OSS swap tier 3 — strum enum derives on config | ✅ Done |
| 37 | 2026-12-05 | OSS swap tier 4 — RegexSet intent corpus, rand jitter | ✅ Done |
| 38 | 2026-12-05 | OSS swap tier 5 — strum AuditKind + GossipKind | ✅ Done |
| 39 | 2026-12-05 | parking_lot sweep — gossip net-types + strum | ✅ Done |
| 40 | 2026-12-05 | parking_lot sweep — p2p_service, hsm, acceptance_reward | ✅ Done |
| 41 | 2026-12-05 | parking_lot sweep — evm.rs + runtime_loop result_cache/paused | ✅ Done |

---

## Active + Upcoming Sprints

### Phase A — Economic Correctness

| Sprint | Title | Key goal | Status |
|--------|-------|---------|--------|
| 42 | Cross-peer UCR settlement | Credit remote peer wallet after P2P success; §62z-gated; both ledger sides settle | ✅ Done |
| 43 | Canonical JSON + base64 OSS | `serde_json_canonicalize` replaces hand-rolled BTreeMap walk; `base64` crate replaces hand-rolled decode | ⬜ Pending |

### Phase B — Structural Decomposition

| Sprint | Title | Key goal | Status |
|--------|-------|---------|--------|
| 44 | Loop decompose: dispatch + settlement trigger | Extract `dispatch_work` (~740 lines) → `work_dispatch.rs`; `handle_mint_signal` → `settlement_trigger.rs` | ⬜ Pending |
| 45 | Loop decompose: P2P routing + cycle orchestration | Extract P2P routing → `p2p_routing.rs`; `run_cycle` → `cycle.rs`; `LoopContext::new` → `loop_context.rs` | ⬜ Pending |
| 46 | backon retry sweep | Replace manual backoff loops with `backon::ExponentialBuilder` throughout | ⬜ Pending |

### Phase C — Proof of Claim

| Sprint | Title | Key goal | Status |
|--------|-------|---------|--------|
| 47 | Cross-process P2P integration test | Two-node E2E: discover, route, execute, assert both ledgers settle correctly | ⬜ Pending |
| 48 | Multi-attestation completion | `IndependentValidator` threshold logic; remove TODO markers; 2-of-3 E2E test | ⬜ Pending |

### Phase D — Operational Completeness

| Sprint | Title | Key goal | Status |
|--------|-------|---------|--------|
| 49 | MCP in-process runtime bridge | `RuntimeHandle` → MCP tools call live `LoopContext` instead of files only | ⬜ Pending |
| 50 | TUI live event subscription | `BroadcastSender<RuntimeEvent>` in loop; TUI renders live work queue + ledger | ⬜ Pending |

---

## Gap Traceability

| Gap ID | Description | Closes in Sprint |
|--------|-------------|-----------------|
| G1 | Cross-peer UCR settlement missing — only local debit, no remote credit | 42 |
| G2 | No cross-process P2P integration test | 47 |
| G3 | Hand-rolled JSON canonicalization (RFC 8785 non-compliant) | 43 |
| G4 | Hand-rolled base64 decode in `remote_assets.rs` | 43 |
| G5 | `runtime_loop.rs` god file — 3,641 lines, 8+ concerns | 44–45 |
| G6 | Custom retry/backoff — manual exponential backoff throughout | 46 |
| G7 | Multi-attestation TODOs — `IndependentValidator` threshold stub | 48 |
| G8 | MCP server disconnected from in-process runtime | 49 |
| G9 | TUI not live-connected to daemon — static snapshot only | 50 |

---

## Closed Security Gaps

| Gap | Location | Closed |
|-----|----------|--------|
| G-01: Sybil admission | `sybil_gate.rs` | Collateral-gated admission |
| G-02: Peer cap circumvention | `credit_ledger.rs` | Collateral staking |
| G-03: Cartel timing evasion | `cartel_guard.rs` | RegistrationTimeLock 300s |
| G-04: Settlement rail substitution | `settlement_manager.rs`, `authority.rs` | §62z financial gate + fingerprint |
| G-05: EVM nonce=0 footgun | `evm.rs`, `chain_anchor.rs` | Explicit nonce/chain_id params |
| G-06: Fake savings baseline | `cost_tracker.rs` | Pricing-table baseline |
| G-07: Non-Linux sandbox silent skip | `lib.rs` | `assert_sandbox_active` |
| G-08: Journal integrity unverified | `state_reader.rs` | seq_monotonic gap detection |
| G-09–G-11: MCP per-tool §62z scope | `urace-mcp/src/tools.rs` | `authority_scope_for_tool()` |
