# URACE Sprint Progress

329 sprints complete across 47 cycles as of 2026-12-13.

---

## Cycles

| # | Sprints | Arc | Closing commit | Status |
|---|---------|-----|----------------|--------|
| — | 1–41 | Foundation — governance kernel, execution loop, economics, P2P, operator CLI | [70728b1](https://github.com/joaoalbertocsjunior/URACE/commit/70728b1) | ✅ Complete |
| 1 | 42–50 | Loop decomposition — economic correctness, P2P integration, operational completeness | [77896dc](https://github.com/joaoalbertocsjunior/URACE/commit/77896dc) | ✅ Complete |
| 2 | 51–56 | Foundation Proof — close each gap with a falsifiable test or CLI command | [eba7d7c](https://github.com/joaoalbertocsjunior/URACE/commit/eba7d7c) | ✅ Complete |
| 3 | 57–71 | Tier 1: Prove single-node loop — plan → execute → quality → mint | [d5b559e](https://github.com/joaoalbertocsjunior/URACE/commit/d5b559e) | ✅ Complete |
| 4 | 72–91 | Tier 2: Prove P2P buy/sell — two nodes, borrow, transfer, settlement | [b4a607d](https://github.com/joaoalbertocsjunior/URACE/commit/b4a607d) | ✅ Complete |
| 5 | 92–101 | Tier 3: Autonomous safe mode — 24h run, feature index, best-default config | [301553c](https://github.com/joaoalbertocsjunior/URACE/commit/301553c) | ✅ Complete |
| 6 | 102–106 | Tier 4: OSS release readiness — onboarding, public API, CHANGELOG, CI gate | [24beb6e](https://github.com/joaoalbertocsjunior/URACE/commit/24beb6e) | ✅ Complete |
| 7 | 107–113 | Proof Gaps — gossip dispatch, full value chain, settlement proof, demo | [0dc1bfa](https://github.com/joaoalbertocsjunior/URACE/commit/0dc1bfa) | ✅ Complete |
| 8 | 114–120 | MVP Hardening — 1000-cycle stability, operator UX, QUICKSTART | [5e0bfd0](https://github.com/joaoalbertocsjunior/URACE/commit/5e0bfd0) | ✅ Complete |
| 9 | 121–127 | Live Network Bootstrap — DNS seed, peer health monitor, NAT, CI gate | [34a6a0a](https://github.com/joaoalbertocsjunior/URACE/commit/34a6a0a) | ✅ Complete |
| 10 | 128–132 | God File Decomposition — LoopContext, test extraction, CLI modules | [dce7e0c](https://github.com/joaoalbertocsjunior/URACE/commit/dce7e0c) | ✅ Complete |
| 11 | 133–140 | Real Settlement — persistent Lightning node, EVM testnet, adversarial proof | [e73fdea](https://github.com/joaoalbertocsjunior/URACE/commit/e73fdea) | ✅ Complete |
| 12 | 141–147 | Real Executor End-to-End — OpenHands CI harness, result cache, quality proof | [9b64d59](https://github.com/joaoalbertocsjunior/URACE/commit/9b64d59) | ✅ Complete |
| 13 | 148–153 | P2P Market Intelligence — clearing price, DHT feature search, reputation | [e1bef3e](https://github.com/joaoalbertocsjunior/URACE/commit/e1bef3e) | ✅ Complete |
| 14 | 154–159 | Operator Experience — contributor setup, TUI network panel, advanced doctor | [fe09cd5](https://github.com/joaoalbertocsjunior/URACE/commit/fe09cd5) | ✅ Complete |
| 15 | 160–163 | Security Hardening — adversarial tests, 10k-cycle load, partition recovery | [a8312fe](https://github.com/joaoalbertocsjunior/URACE/commit/a8312fe) | ✅ Complete |
| 16 | 164–175 | Fragment/Set-Composition Layer — Shamir sharding, borrow-gated reassembly | [8c27219](https://github.com/joaoalbertocsjunior/URACE/commit/8c27219) | ✅ Complete |
| 17 | 176–183 | Operator Intent + Economic Coherence — NL propose, outcome mining, mint feedback | [c5dd28f](https://github.com/joaoalbertocsjunior/URACE/commit/c5dd28f) | ✅ Complete |
| 18 | 184–189 | UX Wiring — daemon mutations, TUI live events, CLI §62z help | [442e248](https://github.com/joaoalbertocsjunior/URACE/commit/442e248) | ✅ Complete |
| 19 | 190–196 | EVM + Lightning Production Rails — testnet, retry, adversarial settlement proof | [e688f7c](https://github.com/joaoalbertocsjunior/URACE/commit/e688f7c) | ✅ Complete |
| 20 | 197–200 | Real Network Genesis — bootstrap node deploy, DNS TXT, first external borrow | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |
| 21 | 201–204 | LLM-Native Intent — Claude intent parser, confidence threshold, dry-run | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |
| 22 | 205–209 | On-Chain Token Economics — UCR ERC20, withdraw bridge, Transfer events | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |
| 23 | 210–214 | Production Hardening — Prometheus metrics, 3-region mesh, cargo-dist | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |
| 25† | 215–218 | DRY/KISS Refactor — AppendStore, RailHandler, TextExtractor, dispatch split | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |
| 24 | 219–222 | Network Effects Activation — market browse, staking, mainnet Lightning | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) | ✅ Complete |

† Cycle 25 was inserted before Cycle 24 by design; sprints run 215–218 then 219–222.
| 41 | 283–287 | Executor Taxonomy & I/O Safety — ExecutorClass enum, NativeProcess injection fix, per-class validation, input schema enforcement | [cac150a](https://github.com/joaoalbertocsjunior/URACE/commit/cac150a) | ✅ Complete |
| 42 | 288–294 | Cost & Goal Provenance — CostType enum, TriggerChain, market_signal_id, `urace goals trace`, KPI ROI queries | [285294f](https://github.com/joaoalbertocsjunior/URACE/commit/285294f) | ✅ Complete |
| 43 | 295–299 | Executor Unavailability Hardening — request timeout, proactive token budget, per-class events, resilience config block | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) | ✅ Complete |
| 44 | 300–306 | Auto-tuning & Market Intelligence — AutoTuneConfig, adaptive quality/timeout/concurrency, market price → goal priority | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) | ✅ Complete |
| 45 | 307–311 | Intent Resilience & Semantic Safety — fallback LLM, LLMApi adapter, semantic injection detection, per-class input sanitization | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) | ✅ Complete |
| 46 | 312–321 | Infrastructure Gaps — urace-config crate, replayability, audit export, OTel bridge, in-toto chain, feature registration, anti-thrashing, P2P market KPI, schema migration | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) | ✅ Complete |
| 47 | 322–329 | Agnostic Executor + AIAgent Hybrid — Executor trait, ClaudeAgentAdapter, CodexAdapter, capability profiles, HybridAIAgentRouter, scope pinning, LLMApi agnostic router | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) | ✅ Complete |
| 26 | 223–226 | Governance Kernel Activation — ReconciliationEngine, AcceptedStateResolver, EvidenceAdmissibility wired into all execution paths | [e649408](https://github.com/joaoalbertocambauva/URACE/commit/e649408) | ✅ Complete |
| 27 | 227–229 | Crash Recovery & Lifecycle Completeness — in-flight checkpoint, 10 LifecycleFailureMode variants, GoalStore idempotency | [3f64728](https://github.com/joaoalbertocambauva/URACE/commit/3f64728) | ✅ Complete |
| 28 | 230–232 | Goal Provenance — provenance fields, journal events, `urace goals trace` command | [63f2d3d](https://github.com/joaoalbertocambauva/URACE/commit/63f2d3d) | ✅ Complete |
| 29 | 233–236 | KPI, Metrics & ROI — auto-ingestion pipeline, KPI-bound templates, ROI ledger | [48a4509](https://github.com/joaoalbertocambauva/URACE/commit/48a4509) | ✅ Complete |
| 30 | 237–241 | Autonomous Product Intelligence — product state inspector, signal ingestion, accepted-state→goal feedback | [7d0f5c1](https://github.com/joaoalbertocambauva/URACE/commit/7d0f5c1) | ✅ Complete |
| 31 | 242–245 | OpenTelemetry Activation — lifecycle, P2P, settlement, authority spans + `urace traces` | [1643b13](https://github.com/joaoalbertocambauva/URACE/commit/1643b13) | ✅ Complete |
| 32 | 246–248 | OpenHands Hardening — layer-diff enforcement, baseline branch isolation, native fallback executor | [0e270f3](https://github.com/joaoalbertocambauva/URACE/commit/0e270f3) | ✅ Complete |
| 33 | 249–251 | Cedar/OPA Policy Adapter — Cedar adapter, OPA adapter, runtime switcher | [65dfbc6](https://github.com/joaoalbertocambauva/URACE/commit/65dfbc6) | ✅ Complete |
| 34 | 252–254 | in-toto + Sigstore Provenance — attestation generator, Sigstore verifier, provenance chain proof | [9e265e1](https://github.com/joaoalbertocambauva/URACE/commit/9e265e1) | ✅ Complete |
| 35 | 255–259 | CLI Completion & Dead Code — duplicate command removal, `urace trial`, `urace update`, market price instance | [e679437](https://github.com/joaoalbertocambauva/URACE/commit/e679437) | ✅ Complete |
| 36 | 260–263 | Coherence & Config Consolidation — TunnelManager removal, chain-units dedup, config consolidation, timestamp consistency | [7608ddd](https://github.com/joaoalbertocambauva/URACE/commit/7608ddd) | ✅ Complete |
| 37 | 264–266 | Temporal Lifecycle Durability — workflow adapter, crash recovery proof, disabled verification | [982cb87](https://github.com/joaoalbertocambauva/URACE/commit/982cb87) | ✅ Complete |
| 38 | 267–269 | Mesh-LLM + LangGraph + Olas — three Tier 3 inference/coordination adapters + CI gate | [407625f](https://github.com/joaoalbertocambauva/URACE/commit/407625f) | ✅ Complete |
| 39 | 270–272 | SPIFFE/SPIRE + immudb + OpenBao — workload identity, immutable ledger, secrets vault + CI gate | [6511e25](https://github.com/joaoalbertocambauva/URACE/commit/6511e25) | ✅ Complete |
| 40 | 273–282 | Production Release Gate — module audit, doc sync, plan.md DoD proof, compile-time bypass prevention, production scenario suite | [9c9fc89](https://github.com/joaoalbertocambauva/URACE/commit/9c9fc89) | ✅ Complete |

---

## Already Built

<details>
<summary>Foundation — Sprints 1–41 ✅ Complete</summary>

Sprints 1–41 established the full architectural foundation: governance kernel (§62z authority boundary, HMAC-chained ledger, intent safety), execution loop (OpenHands integration, quality scoring, UCR mint), economics (AcceptanceRewardEngine, cost model, settlement rails), P2P layer (Kademlia DHT, gossip, sybil collateral, circuit breakers), operator CLI, and an OSS library sweep replacing hand-rolled crypto and retry logic with standard crates (petgraph, governor, backon, strum, parking_lot).

| Sprint | File | Commit |
|--------|------|--------|
| S1: Governance kernel hardening | [docs/sprints/2026-12-04-sprint-1-governance-kernel-hardening.md](docs/sprints/2026-12-04-sprint-1-governance-kernel-hardening.md) | — |
| S2: Execution loop closure | [docs/sprints/2026-12-04-sprint-2-execution-loop-closure.md](docs/sprints/2026-12-04-sprint-2-execution-loop-closure.md) | — |
| S3: Persistent state + quality scoring | [docs/sprints/2026-12-04-sprint-3-persistent-state-quality-scoring.md](docs/sprints/2026-12-04-sprint-3-persistent-state-quality-scoring.md) | — |
| S4: UCR economy activation | [docs/sprints/2026-12-04-sprint-4-ucr-economy-activation.md](docs/sprints/2026-12-04-sprint-4-ucr-economy-activation.md) | — |
| S5: Runtime loop integration | [docs/sprints/2026-12-04-sprint-5-runtime-loop-integration.md](docs/sprints/2026-12-04-sprint-5-runtime-loop-integration.md) | — |
| S6: OpenHands integration | [docs/sprints/2026-12-04-sprint-6-openhands-integration.md](docs/sprints/2026-12-04-sprint-6-openhands-integration.md) | — |
| S7: UCR mint cycle closure + operator CLI | [docs/sprints/2026-12-04-sprint-7-ucr-mint-cycle-closure-operator-cli.md](docs/sprints/2026-12-04-sprint-7-ucr-mint-cycle-closure-operator-cli.md) | [dd187cd](https://github.com/joaoalbertocsjunior/URACE/commit/dd187cd) |
| S8: State durability + auto-goals + observability | [docs/sprints/2026-12-04-sprint-8-state-durability-auto-goals-observability.md](docs/sprints/2026-12-04-sprint-8-state-durability-auto-goals-observability.md) | [09b61f2](https://github.com/joaoalbertocsjunior/URACE/commit/09b61f2) |
| S9: Goal completion + cost tracking | [docs/sprints/2026-12-04-sprint-9-goal-completion-cost-tracking.md](docs/sprints/2026-12-04-sprint-9-goal-completion-cost-tracking.md) | [bcc42b4](https://github.com/joaoalbertocsjunior/URACE/commit/bcc42b4) |
| S10: Cold start + mint confirm + doctor | [docs/sprints/2026-12-04-sprint-10-cold-start-mint-confirm-doctor.md](docs/sprints/2026-12-04-sprint-10-cold-start-mint-confirm-doctor.md) | [7bda449](https://github.com/joaoalbertocsjunior/URACE/commit/7bda449) |
| S11: Goal CLI + stale task GC | [docs/sprints/2026-12-04-sprint-11-goal-cli-stale-task-gc.md](docs/sprints/2026-12-04-sprint-11-goal-cli-stale-task-gc.md) | [30a22ab](https://github.com/joaoalbertocsjunior/URACE/commit/30a22ab) |
| S12: GoalStore replay lint | [docs/sprints/2026-12-04-sprint-12-goalstore-replay-lint.md](docs/sprints/2026-12-04-sprint-12-goalstore-replay-lint.md) | [04e3f15](https://github.com/joaoalbertocsjunior/URACE/commit/04e3f15) |
| S13: Stuck goal recovery | [docs/sprints/2026-12-04-sprint-13-stuck-goal-recovery.md](docs/sprints/2026-12-04-sprint-13-stuck-goal-recovery.md) | [be3ede2](https://github.com/joaoalbertocsjunior/URACE/commit/be3ede2) |
| S14: Pending-only derivation status | [docs/sprints/2026-12-04-sprint-14-pending-only-derivation-status.md](docs/sprints/2026-12-04-sprint-14-pending-only-derivation-status.md) | [1d3955b](https://github.com/joaoalbertocsjunior/URACE/commit/1d3955b) |
| S15: Multi-goal rotation + stub gate | [docs/sprints/2026-12-04-sprint-15-multi-goal-rotation-stub-gate.md](docs/sprints/2026-12-04-sprint-15-multi-goal-rotation-stub-gate.md) | [b578edf](https://github.com/joaoalbertocsjunior/URACE/commit/b578edf) |
| S16: Max concurrent tasks + stuck timeout | [docs/sprints/2026-12-04-sprint-16-max-concurrent-tasks-stuck-timeout.md](docs/sprints/2026-12-04-sprint-16-max-concurrent-tasks-stuck-timeout.md) | [ceb0de4](https://github.com/joaoalbertocsjunior/URACE/commit/ceb0de4) |
| S17: Goal lifecycle observability | [docs/sprints/2026-12-04-sprint-17-goal-lifecycle-observability.md](docs/sprints/2026-12-04-sprint-17-goal-lifecycle-observability.md) | [c280430](https://github.com/joaoalbertocsjunior/URACE/commit/c280430) |
| S18: Runtime loop governance wiring | [docs/sprints/2026-12-04-sprint-18-runtime-loop-governance-wiring.md](docs/sprints/2026-12-04-sprint-18-runtime-loop-governance-wiring.md) | [eafd28d](https://github.com/joaoalbertocsjunior/URACE/commit/eafd28d) |
| S19: P2P data fidelity | [docs/sprints/2026-12-04-sprint-19-p2p-data-fidelity.md](docs/sprints/2026-12-04-sprint-19-p2p-data-fidelity.md) | [b6b45ae](https://github.com/joaoalbertocsjunior/URACE/commit/b6b45ae) |
| S20: P2P reconciliation unlock | [docs/sprints/2026-12-04-sprint-20-p2p-reconciliation-unlock.md](docs/sprints/2026-12-04-sprint-20-p2p-reconciliation-unlock.md) | [6866662](https://github.com/joaoalbertocsjunior/URACE/commit/6866662) |
| S21: Governance guard dispatch admission | [docs/sprints/2026-12-04-sprint-21-governance-guard-dispatch-admission.md](docs/sprints/2026-12-04-sprint-21-governance-guard-dispatch-admission.md) | [593bd58](https://github.com/joaoalbertocsjunior/URACE/commit/593bd58) |
| S22: Governance token CLI | [docs/sprints/2026-12-04-sprint-22-governance-token-cli.md](docs/sprints/2026-12-04-sprint-22-governance-token-cli.md) | [43e1aee](https://github.com/joaoalbertocsjunior/URACE/commit/43e1aee) |
| S23: Operator keypair + token signing | [docs/sprints/2026-12-04-sprint-23-operator-keypair-token-signing.md](docs/sprints/2026-12-04-sprint-23-operator-keypair-token-signing.md) | [d8fdd8d](https://github.com/joaoalbertocsjunior/URACE/commit/d8fdd8d) |
| S24: Keypair rotation | [docs/sprints/2026-12-04-sprint-24-keypair-rotation.md](docs/sprints/2026-12-04-sprint-24-keypair-rotation.md) | [e768f8c](https://github.com/joaoalbertocsjunior/URACE/commit/e768f8c) |
| S25: Governance observability | [docs/sprints/2026-12-04-sprint-25-governance-observability.md](docs/sprints/2026-12-04-sprint-25-governance-observability.md) | [bae0f0b](https://github.com/joaoalbertocsjunior/URACE/commit/bae0f0b) |
| S26: Budget cap enforcement | [docs/sprints/2026-12-04-sprint-26-budget-cap-enforcement.md](docs/sprints/2026-12-04-sprint-26-budget-cap-enforcement.md) | [4aa5a72](https://github.com/joaoalbertocsjunior/URACE/commit/4aa5a72) |
| S27: Prove the loop | [docs/sprints/2026-12-04-sprint-27-prove-the-loop.md](docs/sprints/2026-12-04-sprint-27-prove-the-loop.md) | [29b375b](https://github.com/joaoalbertocsjunior/URACE/commit/29b375b) |
| S28: Harden quick wins | [docs/sprints/2026-12-04-sprint-28-harden-quick-wins.md](docs/sprints/2026-12-04-sprint-28-harden-quick-wins.md) | [34d6d10](https://github.com/joaoalbertocsjunior/URACE/commit/34d6d10) |
| S29: Lifecycle failure wiring | [docs/sprints/2026-12-04-sprint-29-lifecycle-failure-wiring.md](docs/sprints/2026-12-04-sprint-29-lifecycle-failure-wiring.md) | [5cb51a1](https://github.com/joaoalbertocsjunior/URACE/commit/5cb51a1) |
| S30: Financial accuracy | [docs/sprints/2026-12-04-sprint-30-financial-accuracy.md](docs/sprints/2026-12-04-sprint-30-financial-accuracy.md) | [6501d67](https://github.com/joaoalbertocsjunior/URACE/commit/6501d67) |
| S31: Design P2P policy intent | [docs/sprints/2026-12-05-sprint-31-design-p2p-policy-intent.md](docs/sprints/2026-12-05-sprint-31-design-p2p-policy-intent.md) | [55ea3c5](https://github.com/joaoalbertocsjunior/URACE/commit/55ea3c5) |
| S32: Intent safety | [docs/sprints/2026-12-05-sprint-32-intent-safety.md](docs/sprints/2026-12-05-sprint-32-intent-safety.md) | [4707904](https://github.com/joaoalbertocsjunior/URACE/commit/4707904) |
| S33: Attestation E2E | [docs/sprints/2026-12-05-sprint-33-attestation-e2e.md](docs/sprints/2026-12-05-sprint-33-attestation-e2e.md) | [ba3a85e](https://github.com/joaoalbertocsjunior/URACE/commit/ba3a85e) |
| S34: OSS swap tier 1 | [docs/sprints/2026-12-05-sprint-34-oss-swap-tier1.md](docs/sprints/2026-12-05-sprint-34-oss-swap-tier1.md) | [deeb3c6](https://github.com/joaoalbertocsjunior/URACE/commit/deeb3c6) |
| S35: OSS swap tier 2 | [docs/sprints/2026-12-05-sprint-35-oss-swap-tier2.md](docs/sprints/2026-12-05-sprint-35-oss-swap-tier2.md) | [61559cb](https://github.com/joaoalbertocsjunior/URACE/commit/61559cb) |
| S36: OSS swap tier 3 | [docs/sprints/2026-12-05-sprint-36-oss-swap-tier3.md](docs/sprints/2026-12-05-sprint-36-oss-swap-tier3.md) | [5a24cb3](https://github.com/joaoalbertocsjunior/URACE/commit/5a24cb3) |
| S37: OSS swap tier 4 | [docs/sprints/2026-12-05-sprint-37-oss-swap-tier4.md](docs/sprints/2026-12-05-sprint-37-oss-swap-tier4.md) | [df3f991](https://github.com/joaoalbertocsjunior/URACE/commit/df3f991) |
| S38: OSS swap tier 5 | [docs/sprints/2026-12-05-sprint-38-oss-swap-tier5.md](docs/sprints/2026-12-05-sprint-38-oss-swap-tier5.md) | [eefb480](https://github.com/joaoalbertocsjunior/URACE/commit/eefb480) |
| S39: Parking lot gossip strum | [docs/sprints/2026-12-05-sprint-39-parking-lot-gossip-strum.md](docs/sprints/2026-12-05-sprint-39-parking-lot-gossip-strum.md) | [61bfbc4](https://github.com/joaoalbertocsjunior/URACE/commit/61bfbc4) |
| S40: Parking lot sweep | [docs/sprints/2026-12-05-sprint-40-parking-lot-sweep.md](docs/sprints/2026-12-05-sprint-40-parking-lot-sweep.md) | [82be792](https://github.com/joaoalbertocsjunior/URACE/commit/82be792) |
| S41: Parking lot EVM runtime | [docs/sprints/2026-12-05-sprint-41-parking-lot-evm-runtime.md](docs/sprints/2026-12-05-sprint-41-parking-lot-evm-runtime.md) | [70728b1](https://github.com/joaoalbertocsjunior/URACE/commit/70728b1) |

</details>

<details>
<summary>Cycle 1 — Loop Decomposition (Sprints 42–50) ✅ Complete</summary>

**Arc:** Loop decomposition — economic correctness, P2P integration, operational completeness.

| Sprint | Title | Key deliverable |
|--------|-------|-----------------|
| 42 | Cross-peer UCR settlement | Credit remote peer wallet after P2P success; §62z-gated; both ledger sides settle |
| 43 | Canonical JSON + base64 OSS | `serde_json_canonicalizer` + `base64` crate replaces hand-rolled implementations |
| 44 | Loop decompose: dispatch + settlement trigger | Extract `dispatch_work` → `work_dispatch.rs`; `handle_mint_signal` → `settlement_trigger.rs` |
| 45 | Loop decompose: P2P routing + cycle orchestration | Extract P2P routing → `p2p_routing.rs`; `run_cycle` → `cycle.rs`; `LoopContext::new` → `loop_context.rs` |
| 46 | backon retry sweep | Replace manual backoff loops with `backon::ExponentialBuilder` throughout |
| 47 | Cross-process P2P integration test | Two-node E2E: discover, route, execute, assert both ledgers settle correctly |
| 48 | Multi-attestation completion | `IndependentValidator` threshold logic; remove TODO markers; 2-of-3 E2E test |
| 49 | MCP in-process runtime bridge | `RuntimeHandle` → MCP tools call live `LoopContext` instead of files only |
| 50 | TUI live event subscription | `BroadcastSender<RuntimeEvent>` in loop; TUI renders live work queue + ledger |

| Sprint | File | Commit |
|--------|------|--------|
| S42: Cross-peer UCR settlement | [docs/sprints/2026-12-05-sprint-42-cross-peer-ucr-settlement.md](docs/sprints/2026-12-05-sprint-42-cross-peer-ucr-settlement.md) | [fc5fb4e](https://github.com/joaoalbertocsjunior/URACE/commit/fc5fb4e) |
| S43: Canonical JSON + base64 | [docs/sprints/2026-12-05-sprint-43-canonical-json-base64.md](docs/sprints/2026-12-05-sprint-43-canonical-json-base64.md) | [3f4af82](https://github.com/joaoalbertocsjunior/URACE/commit/3f4af82) |
| S44: Loop decompose dispatch | [docs/sprints/2026-12-05-sprint-44-loop-decompose-dispatch.md](docs/sprints/2026-12-05-sprint-44-loop-decompose-dispatch.md) | [9dbeb97](https://github.com/joaoalbertocsjunior/URACE/commit/9dbeb97) |
| S45: Loop decompose cycle | [docs/sprints/2026-12-05-sprint-45-loop-decompose-cycle.md](docs/sprints/2026-12-05-sprint-45-loop-decompose-cycle.md) | [db6093e](https://github.com/joaoalbertocsjunior/URACE/commit/db6093e) |
| S46: backon retry sweep | [docs/sprints/2026-12-05-sprint-46-backon-retry-sweep.md](docs/sprints/2026-12-05-sprint-46-backon-retry-sweep.md) | [28ef500](https://github.com/joaoalbertocsjunior/URACE/commit/28ef500) |
| S47: P2P two-node E2E | [docs/sprints/2026-12-06-sprint-47-p2p-two-node-e2e.md](docs/sprints/2026-12-06-sprint-47-p2p-two-node-e2e.md) | [188502b](https://github.com/joaoalbertocsjunior/URACE/commit/188502b) |
| S48: Multi-attestation | [docs/sprints/2026-12-06-sprint-48-multi-attestation.md](docs/sprints/2026-12-06-sprint-48-multi-attestation.md) | [c168e23](https://github.com/joaoalbertocsjunior/URACE/commit/c168e23) |
| S49: MCP runtime bridge | [docs/sprints/2026-12-06-sprint-49-mcp-runtime-bridge.md](docs/sprints/2026-12-06-sprint-49-mcp-runtime-bridge.md) | [e06a265](https://github.com/joaoalbertocsjunior/URACE/commit/e06a265) |
| S50: TUI live events | [docs/sprints/2026-12-06-sprint-50-tui-live-events.md](docs/sprints/2026-12-06-sprint-50-tui-live-events.md) | [77896dc](https://github.com/joaoalbertocsjunior/URACE/commit/77896dc) |

</details>

<details>
<summary>Cycle 2 — Foundation Proof (Sprints 51–56) ✅ Complete</summary>

**Arc:** Each sprint closes a provable loop with a falsifiable `cargo test` or CLI command. No sprint adds infrastructure that depends on other missing infrastructure.

### Gap closure status

| Gap | Root cause | Sprint | Status |
|-----|-----------|--------|--------|
| G10: Authority gate untested adversarially | Regex phrase block; no forgery/encoding tests | 51 | ✅ |
| G11-MCP: MCP bridge is read-only | RuntimeHandle has no executor handle | 52 | ✅ |
| G12: Operational blindness | RuntimeEvent has only 2 variants | 53 | ✅ |
| G13: No default settlement path | All rails require external infra; silent no-op | 54 | ✅ |
| G14: Cost savings are formula-only | 50% claim never measured on real P2P routing | 55 | ✅ |
| G15: Executor default is a silent mock | No CLI configure, no doctor check | 56 | ✅ |

### Cycle 2 completion criteria — ✅ COMPLETE

After Sprint 56, URACE can claim:
- §62z authority gate is adversarially hardened with a revocation path
- MCP can invoke the executor, closing the autonomous execution path
- Operators have full visibility into authority denials, task lifecycle, and settlement skips
- UCR accumulation is never silent — operators always know their settlement status
- The 50% cost savings claim is empirically testable on real P2P routing
- OpenHands integration has a first-run setup path and integration test

| Sprint | Title | Key deliverable |
|--------|-------|-----------------|
| 51 | Authority adversarial hardening | Forgery/encoding tests; revocation path; `phrase_blocked_with_base64_encoding` test |
| 52 | MCP executor bridge | `RuntimeHandle` wired to live executor; `mcp_execute_task` tool calls OpenHands |
| 53 | RuntimeEvent expansion | `TaskDispatched`, `TaskCompleted`, `AuthorityDenied`, `SettlementSkipped` variants |
| 54 | Settlement default path | `NoneConfirmed` rail accumulates internally; `urace settle status` reports rail |
| 55 | Empirical cost savings | `real_p2p_savings` benchmark; `P2PRoutingCounters` on `LoopContext`; CI floor 30% |
| 56 | Executor first-run path | `NativeBootstrapExecutor` doctor check; `urace configure executor` wizard |

| Sprint | File | Commit |
|--------|------|--------|
| S51: Authority adversarial hardening | [docs/sprints/2026-12-06-sprint-51-authority-adversarial-hardening.md](docs/sprints/2026-12-06-sprint-51-authority-adversarial-hardening.md) | [af8bc73](https://github.com/joaoalbertocsjunior/URACE/commit/af8bc73) |
| S52: MCP executor bridge | [docs/sprints/2026-12-06-sprint-52-mcp-executor-bridge.md](docs/sprints/2026-12-06-sprint-52-mcp-executor-bridge.md) | [d5b90bf](https://github.com/joaoalbertocsjunior/URACE/commit/d5b90bf) |
| S53: RuntimeEvent expansion | [docs/sprints/2026-12-06-sprint-53-runtime-event-expansion.md](docs/sprints/2026-12-06-sprint-53-runtime-event-expansion.md) | [c0f44c8](https://github.com/joaoalbertocsjunior/URACE/commit/c0f44c8) |
| S54: Settlement default path | [docs/sprints/2026-12-06-sprint-54-settlement-default-path.md](docs/sprints/2026-12-06-sprint-54-settlement-default-path.md) | [a2226c3](https://github.com/joaoalbertocsjunior/URACE/commit/a2226c3) |
| S55: Empirical cost savings | [docs/sprints/2026-12-06-sprint-55-empirical-cost-savings.md](docs/sprints/2026-12-06-sprint-55-empirical-cost-savings.md) | [82205c2](https://github.com/joaoalbertocsjunior/URACE/commit/82205c2) |
| S56: Executor first-run path | [docs/sprints/2026-12-06-sprint-56-executor-first-run-path.md](docs/sprints/2026-12-06-sprint-56-executor-first-run-path.md) | [eba7d7c](https://github.com/joaoalbertocsjunior/URACE/commit/eba7d7c) |

</details>

<details>
<summary>Cycle 3 — Tier 1: Prove single-node loop (Sprints 57–71) ✅ Complete</summary>

**Arc:** Get a real goal completing end-to-end with actual Claude API call + real executor + quality score + UCR mint. Then make it recursive (re-queue until quality threshold).

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G16: Real planner never integration-tested | No HTTP stub for Anthropic API | 57 |
| G17: Quality threshold hardcoded, no re-queue | 0.5 constant in work_dispatch.rs | 58 |
| G18: No global cost ceiling | ResourcesConfig has no max_total_usd | 59 |
| G19: Regression allows re-mint on quality drop | No baseline score comparison | 60 |
| G20: No pass counter on goals | Goal struct missing pass_count | 61 |
| G21: No end-to-end CI test for goal lifecycle | LoopContext has no test builder | 62 |
| G22: testing/runtime scopes never complete | goal_score_delta falls through | 63 |
| G23: OpenHands dispatch path not integration-tested | No LoopContext injection | 64 |
| G24: UCR balance not visible via CLI | settle status ignores credit ledger | 65 |
| G25: Stub mode posts fake work | derive_work_from_goals runs in stub | 66 |
| G26: Config fields not validated at startup | No validate() on RuntimeConfig | 67 |
| G27: Seccomp assert not in dispatch path | pool_adapter.rs has no sandbox assert | 68 |
| G28: Startup failures swallowed silently | GoalStore open uses unwrap_or_else | 69 |
| G29: advance_goal_from_task has no unit test | Inline in mod.rs, no test | 70 |
| G30: No single test for plan→execute→mint | Components tested in isolation only | 71 |

### Tier 1 completion criterion

`cargo test -p urace --features test-utils,openhands -- tier1_e2e_smoke` passes.

| Sprint | File | Commit |
|--------|------|--------|
| S57: Real planner integration test | [docs/sprints/2026-12-06-sprint-57-real-planner-integration-test.md](docs/sprints/2026-12-06-sprint-57-real-planner-integration-test.md) | [b294b02](https://github.com/joaoalbertocsjunior/URACE/commit/b294b02) |
| S58: Quality score threshold exit | [docs/sprints/2026-12-06-sprint-58-quality-score-threshold-exit.md](docs/sprints/2026-12-06-sprint-58-quality-score-threshold-exit.md) | [3c6ecfc](https://github.com/joaoalbertocsjunior/URACE/commit/3c6ecfc) |
| S59: Cost ceiling loop exit | [docs/sprints/2026-12-06-sprint-59-cost-ceiling-loop-exit.md](docs/sprints/2026-12-06-sprint-59-cost-ceiling-loop-exit.md) | [4a79b64](https://github.com/joaoalbertocsjunior/URACE/commit/4a79b64) |
| S60: Regression detection no remint | [docs/sprints/2026-12-06-sprint-60-regression-detection-no-remint.md](docs/sprints/2026-12-06-sprint-60-regression-detection-no-remint.md) | [1dec7fb](https://github.com/joaoalbertocsjunior/URACE/commit/1dec7fb) |
| S61: Goal requeue multipass | [docs/sprints/2026-12-06-sprint-61-goal-requeue-multipass.md](docs/sprints/2026-12-06-sprint-61-goal-requeue-multipass.md) | [ba82a81](https://github.com/joaoalbertocsjunior/URACE/commit/ba82a81) |
| S62: CI goal lifecycle integration test | [docs/sprints/2026-12-06-sprint-62-ci-goal-lifecycle-integration-test.md](docs/sprints/2026-12-06-sprint-62-ci-goal-lifecycle-integration-test.md) | [5170e92](https://github.com/joaoalbertocsjunior/URACE/commit/5170e92) |
| S63: Goal score delta all scopes | [docs/sprints/2026-12-06-sprint-63-goal-score-delta-all-scopes.md](docs/sprints/2026-12-06-sprint-63-goal-score-delta-all-scopes.md) | [275b917](https://github.com/joaoalbertocsjunior/URACE/commit/275b917) |
| S64: OpenHands real execution integration | [docs/sprints/2026-12-06-sprint-64-openhands-real-execution-integration.md](docs/sprints/2026-12-06-sprint-64-openhands-real-execution-integration.md) | [1a5732a](https://github.com/joaoalbertocsjunior/URACE/commit/1a5732a) |
| S65: UCR mint confirmed end-to-end | [docs/sprints/2026-12-06-sprint-65-ucr-mint-confirmed-end-to-end.md](docs/sprints/2026-12-06-sprint-65-ucr-mint-confirmed-end-to-end.md) | [ec81c3b](https://github.com/joaoalbertocsjunior/URACE/commit/ec81c3b) |
| S66: Planner kind stuck guard | [docs/sprints/2026-12-06-sprint-66-planner-kind-stuck-guard.md](docs/sprints/2026-12-06-sprint-66-planner-kind-stuck-guard.md) | [35b5336](https://github.com/joaoalbertocsjunior/URACE/commit/35b5336) |
| S67: Auto-goals config validation | [docs/sprints/2026-12-06-sprint-67-auto-goals-config-validation.md](docs/sprints/2026-12-06-sprint-67-auto-goals-config-validation.md) | [3339757](https://github.com/joaoalbertocsjunior/URACE/commit/3339757) |
| S68: Local executor seccomp assert | [docs/sprints/2026-12-06-sprint-68-local-executor-seccomp-assert.md](docs/sprints/2026-12-06-sprint-68-local-executor-seccomp-assert.md) | [b15eba7](https://github.com/joaoalbertocsjunior/URACE/commit/b15eba7) |
| S69: Loop context startup invariant checks | [docs/sprints/2026-12-06-sprint-69-loop-context-startup-invariant-checks.md](docs/sprints/2026-12-06-sprint-69-loop-context-startup-invariant-checks.md) | [8dc59aa](https://github.com/joaoalbertocsjunior/URACE/commit/8dc59aa) |
| S70: Advance goal from task wiring | [docs/sprints/2026-12-06-sprint-70-advance-goal-from-task-wiring.md](docs/sprints/2026-12-06-sprint-70-advance-goal-from-task-wiring.md) | [f849e9e](https://github.com/joaoalbertocsjunior/URACE/commit/f849e9e) |
| S71: Tier 1 E2E smoke test | [docs/sprints/2026-12-06-sprint-71-tier1-e2e-smoke-test.md](docs/sprints/2026-12-06-sprint-71-tier1-e2e-smoke-test.md) | [d5b559e](https://github.com/joaoalbertocsjunior/URACE/commit/d5b559e) |

</details>

<details>
<summary>Cycle 4 — Tier 2: Prove P2P buy/sell (Sprints 72–91) ✅ Complete</summary>

**Arc:** Two nodes, Node A publishes a result, Node B discovers it, borrows it cheaper than direct executor, payment clears, both ledgers settle.

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G31: AssetRegistry has no capability_tags | Asset struct missing field | 72 |
| G32: No pre-dispatch asset cache lookup | Routing skips local registry | 73 |
| G33: Bid request/response not tested over real UDP | Synthetic bids only | 74 |
| G34: Serve side is a stub | TaskExecutionRpc::serve_request missing | 75 |
| G35: Cross-node ledger credit never sent | LedgerCredit message missing | 76 |
| G36: No full two-node test with real protocol | Each component tested in isolation | 77 |
| G37: Capability filter missing in routing | route_task ignores PeerCapabilities | 78 |
| G38: Ledger replay not tested after borrow | No journal replay proof test | 79 |
| G39: No network bootstrap CLI | urace network subcommand missing | 80 |
| G40: Sell-side pricing logic missing | work_market_rpc.rs stub | 81 |
| G41: Dead peers retry every cycle | No per-peer circuit breaker | 82 |
| G42: AssetRegistry earn not called on borrow | serve_request doesn't update registry | 83 |
| G43: Evidence pipeline not tested two-node | No test with real sandbox_hash | 84 |
| G44: Sybil collateral not checked at routing time | route_task ignores SybilRegistry | 85 |
| G45: Peer reputation not used in routing | ImprovementLoop disconnected from router | 86 |
| G46: External IP never discovered | No STUN probe on startup | 87 |
| G47: Asset announcements local only | No gossip for new registrations | 88 |
| G48: Multi-bid selection not tested | Only single-bid scenarios tested | 89 |
| G49: No combined two-node smoke test | Components proven in isolation only | 90 |
| G50: P2P tests flaky on port conflicts | No shared wait_for_peer_count helper | 91 |

### Tier 2 completion criterion

`cargo test -p urace --features test-utils,openhands,full_p2p_test -- tier2_two_node_full_borrow_cycle` passes.

| Sprint | File | Commit |
|--------|------|--------|
| S72: Feature capability tagging | [docs/sprints/2026-12-06-sprint-72-feature-capability-tagging.md](docs/sprints/2026-12-06-sprint-72-feature-capability-tagging.md) | [f09a412](https://github.com/joaoalbertocsjunior/URACE/commit/f09a412) |
| S73: Asset registry routing search | [docs/sprints/2026-12-06-sprint-73-asset-registry-routing-search.md](docs/sprints/2026-12-06-sprint-73-asset-registry-routing-search.md) | [23d3757](https://github.com/joaoalbertocsjunior/URACE/commit/23d3757) |
| S74: Peer bid protocol request-response | [docs/sprints/2026-12-06-sprint-74-peer-bid-protocol-request-response.md](docs/sprints/2026-12-06-sprint-74-peer-bid-protocol-request-response.md) | [d4877cd](https://github.com/joaoalbertocsjunior/URACE/commit/d4877cd) |
| S75: Borrow execution deliver cached result | [docs/sprints/2026-12-06-sprint-75-borrow-execution-deliver-cached-result.md](docs/sprints/2026-12-06-sprint-75-borrow-execution-deliver-cached-result.md) | [36f155d](https://github.com/joaoalbertocsjunior/URACE/commit/36f155d) |
| S76: UCR transfer borrower pays lender earns | [docs/sprints/2026-12-06-sprint-76-ucr-transfer-borrower-pays-lender-earns.md](docs/sprints/2026-12-06-sprint-76-ucr-transfer-borrower-pays-lender-earns.md) | [09997d6](https://github.com/joaoalbertocsjunior/URACE/commit/09997d6) |
| S77: Two-node in-process integration test | [docs/sprints/2026-12-06-sprint-77-two-node-inprocess-integration-test.md](docs/sprints/2026-12-06-sprint-77-two-node-inprocess-integration-test.md) | [6bc7da2](https://github.com/joaoalbertocsjunior/URACE/commit/6bc7da2) |
| S78: Service registry capability filter | [docs/sprints/2026-12-06-sprint-78-service-registry-capability-filter.md](docs/sprints/2026-12-06-sprint-78-service-registry-capability-filter.md) | [1478fb2](https://github.com/joaoalbertocsjunior/URACE/commit/1478fb2) |
| S79: P2P settlement proof test | [docs/sprints/2026-12-06-sprint-79-p2p-settlement-proof-test.md](docs/sprints/2026-12-06-sprint-79-p2p-settlement-proof-test.md) | [fda5b63](https://github.com/joaoalbertocsjunior/URACE/commit/fda5b63) |
| S80: Peer discovery bootstrap CLI | [docs/sprints/2026-12-06-sprint-80-peer-discovery-bootstrap-cli.md](docs/sprints/2026-12-06-sprint-80-peer-discovery-bootstrap-cli.md) | [b77a0c8](https://github.com/joaoalbertocsjunior/URACE/commit/b77a0c8) |
| S81: Work market RPC sell-side | [docs/sprints/2026-12-06-sprint-81-work-market-rpc-sell-side.md](docs/sprints/2026-12-06-sprint-81-work-market-rpc-sell-side.md) | [1bf28f8](https://github.com/joaoalbertocsjunior/URACE/commit/1bf28f8) |
| S82: P2P failure recovery circuit breaker | [docs/sprints/2026-12-06-sprint-82-p2p-failure-recovery-circuit-breaker.md](docs/sprints/2026-12-06-sprint-82-p2p-failure-recovery-circuit-breaker.md) | [99f987d](https://github.com/joaoalbertocsjunior/URACE/commit/99f987d) |
| S83: Borrow accounting asset earn | [docs/sprints/2026-12-06-sprint-83-borrow-accounting-asset-earn.md](docs/sprints/2026-12-06-sprint-83-borrow-accounting-asset-earn.md) | [2618a9b](https://github.com/joaoalbertocsjunior/URACE/commit/2618a9b) |
| S84: P2P evidence admissibility two-node | [docs/sprints/2026-12-06-sprint-84-p2p-evidence-admissibility-two-node.md](docs/sprints/2026-12-06-sprint-84-p2p-evidence-admissibility-two-node.md) | [e996553](https://github.com/joaoalbertocsjunior/URACE/commit/e996553) |
| S85: P2P sybil collateral enforcement | [docs/sprints/2026-12-06-sprint-85-p2p-sybil-collateral-enforcement.md](docs/sprints/2026-12-06-sprint-85-p2p-sybil-collateral-enforcement.md) | [da95f7f](https://github.com/joaoalbertocsjunior/URACE/commit/da95f7f) |
| S86: Peer reputation score delta | [docs/sprints/2026-12-06-sprint-86-peer-reputation-score-delta.md](docs/sprints/2026-12-06-sprint-86-peer-reputation-score-delta.md) | [5ab5876](https://github.com/joaoalbertocsjunior/URACE/commit/5ab5876) |
| S87: P2P NAT traversal STUN | [docs/sprints/2026-12-06-sprint-87-p2p-nat-traversal-stun.md](docs/sprints/2026-12-06-sprint-87-p2p-nat-traversal-stun.md) | [27f988e](https://github.com/joaoalbertocsjunior/URACE/commit/27f988e) |
| S88: P2P gossip asset announcement | [docs/sprints/2026-12-06-sprint-88-p2p-gossip-asset-announcement.md](docs/sprints/2026-12-06-sprint-88-p2p-gossip-asset-announcement.md) | [5f837ec](https://github.com/joaoalbertocsjunior/URACE/commit/5f837ec) |
| S89: P2P market clearing price | [docs/sprints/2026-12-06-sprint-89-p2p-market-clearing-price.md](docs/sprints/2026-12-06-sprint-89-p2p-market-clearing-price.md) | [ff86b02](https://github.com/joaoalbertocsjunior/URACE/commit/ff86b02) |
| S90: Tier 2 E2E smoke test | [docs/sprints/2026-12-06-sprint-90-tier2-e2e-smoke-test.md](docs/sprints/2026-12-06-sprint-90-tier2-e2e-smoke-test.md) | [4fc22b7](https://github.com/joaoalbertocsjunior/URACE/commit/4fc22b7) |
| S91: P2P network integration CI gate | [docs/sprints/2026-12-06-sprint-91-p2p-network-integration-ci-gate.md](docs/sprints/2026-12-06-sprint-91-p2p-network-integration-ci-gate.md) | [b4a607d](https://github.com/joaoalbertocsjunior/URACE/commit/b4a607d) |

</details>

<details>
<summary>Cycle 5 — Tier 3: Autonomous safe mode + feature index (Sprints 92–101) ✅ Complete</summary>

**Arc:** Safe unsupervised 24h run, feature index ledger, best-default config that works out of box.

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G51: No safe-mode preset | RuntimeConfig::safe_mode() missing | 92 |
| G52: No feature index JSONL | AssetRegistry journal not human-readable | 93 |
| G53: No heartbeat file | Loop writes no health indicator | 94 |
| G54: urace init is non-interactive | handle_init has no wizard | 95 |
| G55: No operator dashboard summary | urace status shows minimal fields | 96 |
| G56: goal_templates never seeded | config.goal_templates ignored in cold-start | 97 |
| G57: No audit log CLI reader | No urace audit subcommand | 98 |
| G58: max_total_usd is lifetime not daily | No daily budget window | 99 |
| G59: No multi-cycle stress test | Components tested in isolation only | 100 |
| G60: Feature index not network-searchable | DHT store/lookup missing | 101 |

### Tier 3 completion criterion

`cargo test -p urace --features test-utils -- safe_mode_100_cycle_simulation` passes.

| Sprint | File | Commit |
|--------|------|--------|
| S92: Safe autonomous mode config | [docs/sprints/2026-12-06-sprint-92-safe-autonomous-mode-config.md](docs/sprints/2026-12-06-sprint-92-safe-autonomous-mode-config.md) | [ac74ada](https://github.com/joaoalbertocsjunior/URACE/commit/ac74ada) |
| S93: Feature index ledger | [docs/sprints/2026-12-06-sprint-93-feature-index-ledger.md](docs/sprints/2026-12-06-sprint-93-feature-index-ledger.md) | [9eb0990](https://github.com/joaoalbertocsjunior/URACE/commit/9eb0990) |
| S94: 24h run watchdog | [docs/sprints/2026-12-06-sprint-94-24h-run-watchdog.md](docs/sprints/2026-12-06-sprint-94-24h-run-watchdog.md) | [726ba0f](https://github.com/joaoalbertocsjunior/URACE/commit/726ba0f) |
| S95: Best default config wizard | [docs/sprints/2026-12-06-sprint-95-best-default-config-wizard.md](docs/sprints/2026-12-06-sprint-95-best-default-config-wizard.md) | [911948e](https://github.com/joaoalbertocsjunior/URACE/commit/911948e) |
| S96: Operator dashboard summary | [docs/sprints/2026-12-06-sprint-96-operator-dashboard-summary.md](docs/sprints/2026-12-06-sprint-96-operator-dashboard-summary.md) | [a92b8c9](https://github.com/joaoalbertocsjunior/URACE/commit/a92b8c9) |
| S97: Goal templates operator-defined | [docs/sprints/2026-12-06-sprint-97-goal-templates-operator-defined.md](docs/sprints/2026-12-06-sprint-97-goal-templates-operator-defined.md) | [b005079](https://github.com/joaoalbertocsjunior/URACE/commit/b005079) |
| S98: Audit log CLI reader | [docs/sprints/2026-12-06-sprint-98-audit-log-cli-reader.md](docs/sprints/2026-12-06-sprint-98-audit-log-cli-reader.md) | [5fb8589](https://github.com/joaoalbertocsjunior/URACE/commit/5fb8589) |
| S99: Daily budget reset and report | [docs/sprints/2026-12-06-sprint-99-daily-budget-reset-and-report.md](docs/sprints/2026-12-06-sprint-99-daily-budget-reset-and-report.md) | [fb18353](https://github.com/joaoalbertocsjunior/URACE/commit/fb18353) |
| S100: Tier 3 24h safe run smoke | [docs/sprints/2026-12-06-sprint-100-tier3-24h-safe-run-smoke.md](docs/sprints/2026-12-06-sprint-100-tier3-24h-safe-run-smoke.md) | [2a54ebe](https://github.com/joaoalbertocsjunior/URACE/commit/2a54ebe) |
| S101: Feature index P2P searchable | [docs/sprints/2026-12-06-sprint-101-feature-index-p2p-searchable.md](docs/sprints/2026-12-06-sprint-101-feature-index-p2p-searchable.md) | [301553c](https://github.com/joaoalbertocsjunior/URACE/commit/301553c) |

</details>

<details>
<summary>Cycle 6 — Tier 4: OSS release readiness (Sprints 102–106) ✅ Complete</summary>

**Arc:** 10-minute onboarding, operator dashboard readable by non-experts, clean public API, CHANGELOG, release CI gate.

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G61: No onboarding verification script | Manual testing only | 102 |
| G62: Error messages non-actionable | No actionable_error() helper | 103 |
| G63: Test-only types in public API | AlwaysAllow etc. publicly exported | 104 |
| G64: No CHANGELOG | Never created | 105 |
| G65: No single release CI gate | Gates scattered across sprints | 106 |

### Tier 4 completion criterion

GitHub Actions `release-gate.yml` workflow run: all 8 steps pass.

| Sprint | File | Commit |
|--------|------|--------|
| S102: 10-minute onboarding test | [docs/sprints/2026-12-06-sprint-102-10-minute-onboarding-test.md](docs/sprints/2026-12-06-sprint-102-10-minute-onboarding-test.md) | [f8a3d4a](https://github.com/joaoalbertocsjunior/URACE/commit/f8a3d4a) |
| S103: Operator error messages | [docs/sprints/2026-12-06-sprint-103-operator-error-messages.md](docs/sprints/2026-12-06-sprint-103-operator-error-messages.md) | [de305ca](https://github.com/joaoalbertocsjunior/URACE/commit/de305ca) |
| S104: Crate public API cleanup | [docs/sprints/2026-12-06-sprint-104-crate-public-api-cleanup.md](docs/sprints/2026-12-06-sprint-104-crate-public-api-cleanup.md) | [4c45bca](https://github.com/joaoalbertocsjunior/URACE/commit/4c45bca) |
| S105: CHANGELOG and semver | [docs/sprints/2026-12-06-sprint-105-changelog-and-semver.md](docs/sprints/2026-12-06-sprint-105-changelog-and-semver.md) | [fe91a63](https://github.com/joaoalbertocsjunior/URACE/commit/fe91a63) |
| S106: OSS release CI gate | [docs/sprints/2026-12-06-sprint-106-oss-release-ci-gate.md](docs/sprints/2026-12-06-sprint-106-oss-release-ci-gate.md) | [24beb6e](https://github.com/joaoalbertocsjunior/URACE/commit/24beb6e) |

</details>

<details>
<summary>Cycle 7 — Proof Gaps (Sprints 107–113) ✅ Complete</summary>

**Arc:** The three hard gaps identified in the Sprint 106 strategic reassessment — cross-node gossip-cache dispatch, full value chain proof, settlement proof — are closed. Each sprint produces a falsifiable test or runnable script. No new infrastructure; only wire-ups and proofs of what already exists.

**What the reassessment found (Sprint 106 baseline):**
- `remote_asset_cache` (populated by gossip) is never queried in `work_dispatch.rs`. Cross-node borrowing is structurally unreachable at dispatch time despite gossip working correctly.
- No single test covers the complete chain: plan → execute → requeue → accept → register → second dispatch → cache hit.
- Settlement `simulate_settle()` is not a proof; real Lightning API proof is env-gated and missing.
- No demo artifact or real executor runbook.

**What is explicitly NOT being built in this cycle:**
- DHT-backed sybil registry (requires live network)
- NAT traversal / STUN (Sprint 87 scope — deferred to Post-MVP)
- P2P market clearing price (Sprint 89 scope — requires live peers)
- EVM/Polygon live settlement (stub sufficient for MVP)
- TUI improvements
- Peer reputation scoring refinements
- Cross-node distributed sybil resistance

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G66: Gossip cache unreachable in dispatch | `remote_asset_cache` never queried in `work_dispatch.rs` | 107 |
| G67: No end-to-end value chain proof | plan→requeue→accept→register→cache-hit not in one test | 108 |
| G68: Cross-node gossip borrow not tested | gossip announce → remote dispatch not covered | 109 |
| G69: Settlement proof is mock-only | Real Lightning API never called under test | 110 |
| G70: No real executor runbook | MockOpenHandsServer only; no human-runnable proof script | 111 |
| G71: No demo artifact | No one-command demo of the value proposition | 112 |
| G72: New gates not in CI | full_value_chain_smoke, two_node_gossip_borrow not gated | 113 |

### Cycle 7 completion criteria

```sh
cargo test -p urace --features test-utils,openhands -- full_value_chain_smoke
cargo test -p urace --features test-utils,openhands,full_p2p_test -- two_node_gossip_borrow_cycle
bash scripts/demo.sh   # no API key needed; shows cache-hit savings
```

All pass. `release-gate.yml` updated.

| Sprint | File | Commit |
|--------|------|--------|
| S107: Gossip cache dispatch wire | [docs/sprints/2026-12-06-sprint-107-gossip-cache-dispatch-wire.md](docs/sprints/2026-12-06-sprint-107-gossip-cache-dispatch-wire.md) | [6fd41c0](https://github.com/joaoalbertocsjunior/URACE/commit/6fd41c0) |
| S108: Full value chain smoke test | [docs/sprints/2026-12-06-sprint-108-full-value-chain-smoke-test.md](docs/sprints/2026-12-06-sprint-108-full-value-chain-smoke-test.md) | [2674c71](https://github.com/joaoalbertocsjunior/URACE/commit/2674c71) |
| S109: Two-node gossip borrow cycle | [docs/sprints/2026-12-06-sprint-109-two-node-gossip-borrow-cycle.md](docs/sprints/2026-12-06-sprint-109-two-node-gossip-borrow-cycle.md) | [26c52c2](https://github.com/joaoalbertocsjunior/URACE/commit/26c52c2) |
| S110: Settlement live test env-gated | [docs/sprints/2026-12-06-sprint-110-settlement-live-test-env-gated.md](docs/sprints/2026-12-06-sprint-110-settlement-live-test-env-gated.md) | [00e5397](https://github.com/joaoalbertocsjunior/URACE/commit/00e5397) |
| S111: Real executor runbook script | [docs/sprints/2026-12-06-sprint-111-real-executor-runbook-script.md](docs/sprints/2026-12-06-sprint-111-real-executor-runbook-script.md) | [7948812](https://github.com/joaoalbertocsjunior/URACE/commit/7948812) |
| S112: Demo script and demo repo | [docs/sprints/2026-12-06-sprint-112-demo-script-and-demo-repo.md](docs/sprints/2026-12-06-sprint-112-demo-script-and-demo-repo.md) | [86db74e](https://github.com/joaoalbertocsjunior/URACE/commit/86db74e) |
| S113: Cycle 4 CI gate and docs | [docs/sprints/2026-12-06-sprint-113-cycle4-ci-gate-and-docs.md](docs/sprints/2026-12-06-sprint-113-cycle4-ci-gate-and-docs.md) | [0dc1bfa](https://github.com/joaoalbertocsjunior/URACE/commit/0dc1bfa) |

</details>

<details>
<summary>Cycle 8 — MVP Hardening (Sprints 114–120) ✅ Complete</summary>

**Arc:** Make URACE safe and clear to put in front of a first-time user. Loop stability proven over 1000 cycles. `urace status` surfaces the value proposition numbers. `urace init` leaves zero doctor issues. QUICKSTART and README lead with value, not architecture. Telemetry command gives operators a debug surface without TUI.

**What is explicitly NOT being built in this cycle:**
- Multi-peer attestation refinements (threshold logic already complete)
- Advanced goal templates (operator-defined, Sprint 97 scope)
- Audit log CLI reader beyond existing `urace audit` (Sprint 98 scope)
- EVM live settlement
- Full operator dashboard (Sprint 96 scope)
- P2P DHT feature search (requires live network)

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G73: No 1000-cycle stability proof | safe_mode test only 100 cycles | 114 |
| G74: Savings/cache metrics not in `urace status` | P2PRoutingCounters not surfaced in CLI | 115 |
| G75: No QUICKSTART or operator-first README | Docs lead with architecture, not value | 116 |
| G76: No cycle latency CI floor | Regressions in timing invisible to CI | 117 |
| G77: Interactive init not default; doctor issues post-init | `interactive-init` feature-gated, wizard incomplete | 118 |
| G78: No telemetry tail command | Operators must read raw JSONL to debug first run | 119 |
| G79: MVP criteria not formally stated | No single document confirms all gaps closed | 120 |

### Cycle 8 completion criteria

```sh
cargo test -p urace --features test-utils -- stability_1000_cycles
cargo test -p urace --features test-utils -- cycle_latency_under_ceiling
urace init --non-interactive && urace doctor  # → 0 issues
urace run --cycles 3 && urace telemetry --tail 10
bash scripts/demo.sh  # cache hits shown on second run
```

All pass. PROGRESS.md marks both Cycles 7 and 8 complete.

| Sprint | File | Commit |
|--------|------|--------|
| S114: Loop stability 1000 cycle | [docs/sprints/2026-12-06-sprint-114-loop-stability-1000-cycle.md](docs/sprints/2026-12-06-sprint-114-loop-stability-1000-cycle.md) | [5a128a2](https://github.com/joaoalbertocsjunior/URACE/commit/5a128a2) |
| S115: Status summary surface savings | [docs/sprints/2026-12-06-sprint-115-status-summary-surface-savings.md](docs/sprints/2026-12-06-sprint-115-status-summary-surface-savings.md) | [686a4f2](https://github.com/joaoalbertocsjunior/URACE/commit/686a4f2) |
| S116: QUICKSTART and README | [docs/sprints/2026-12-06-sprint-116-quickstart-and-readme.md](docs/sprints/2026-12-06-sprint-116-quickstart-and-readme.md) | [9a031be](https://github.com/joaoalbertocsjunior/URACE/commit/9a031be) |
| S117: Performance baseline cycle latency | [docs/sprints/2026-12-06-sprint-117-performance-baseline-cycle-latency.md](docs/sprints/2026-12-06-sprint-117-performance-baseline-cycle-latency.md) | [6316158](https://github.com/joaoalbertocsjunior/URACE/commit/6316158) |
| S118: Interactive init wizard completeness | [docs/sprints/2026-12-06-sprint-118-interactive-init-wizard-completeness.md](docs/sprints/2026-12-06-sprint-118-interactive-init-wizard-completeness.md) | [8f73445](https://github.com/joaoalbertocsjunior/URACE/commit/8f73445) |
| S119: Telemetry tail command | [docs/sprints/2026-12-06-sprint-119-telemetry-tail-command.md](docs/sprints/2026-12-06-sprint-119-telemetry-tail-command.md) | [ebd5af2](https://github.com/joaoalbertocsjunior/URACE/commit/ebd5af2) |
| S120: Cycle 5 MVP release criteria | [docs/sprints/2026-12-06-sprint-120-cycle5-mvp-release-criteria.md](docs/sprints/2026-12-06-sprint-120-cycle5-mvp-release-criteria.md) | [5e0bfd0](https://github.com/joaoalbertocsjunior/URACE/commit/5e0bfd0) |

</details>

<details>
<summary>Cycle 9 — Live Network Bootstrap (Sprints 121–127) ✅ Complete</summary>

**Arc:** With MVP complete, the first structural gap to close is the absence of real peers. URACE has a Kademlia DHT, STUN probing, bootstrap ping, and P2P gossip — but zero external peers have ever connected. Cycle 9 wires the STUN/NAT result into startup and status output, adds DNS TXT lookup as a bootstrap peer fallback, and proves two nodes can discover each other over real loopback transport. The P2P savings claim only has meaning once there are peers to route to.

**What is explicitly NOT being built in this cycle:**
- Lightning or EVM live settlement (Cycle 11)
- God-file decomposition (Cycle 10)
- OpenHands real executor harness (Cycle 12)
- Market clearing price oracle (Cycle 13, requires live bid data)

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G80: NAT type never surfaced | `check_nat()` exists in `urace-net/src/nat.rs` but `P2PService.start_async()` never calls it | 121 |
| G81: Bootstrap peers default empty; no DNS fallback | `URACE_BOOTSTRAP_PEERS` env var defaults to `[]`; no fallback mechanism | 122 |
| G82: No bootstrap node runbook | Operators cannot set up a discoverable testnet node | 123 |
| G83: `urace status` has no network field | P2P peer count and NAT type invisible to operators | 124 |
| G84: Dead peers never reconnected | `P2PService` has no health monitor or reconnect loop | 125 |
| G85: No test of real two-node loopback discovery | P2P integration tests use in-process mocks only | 126 |
| G86: Live network bootstrap not in CI | No gate proves discovery path is reachable | 127 |

### Cycle 9 completion criteria

```sh
cargo test -p urace-p2p -- nat_type_surfaced_on_startup
cargo test -p urace-p2p -- dns_seed_fallback_returns_peers
cargo test -p urace -- status_network_shows_peer_count
cargo test -p urace --features p2p_loopback_test -- two_node_loopback_discovery
```

| Sprint | File | Commit |
|--------|------|--------|
| S121: STUN NAT wiring P2P startup | [docs/sprints/2026-12-07-sprint-121-stun-nat-wiring-p2p-startup.md](docs/sprints/2026-12-07-sprint-121-stun-nat-wiring-p2p-startup.md) | [65bfa31](https://github.com/joaoalbertocsjunior/URACE/commit/65bfa31) |
| S122: DNS seed bootstrap peers | [docs/sprints/2026-12-07-sprint-122-dns-seed-bootstrap-peers.md](docs/sprints/2026-12-07-sprint-122-dns-seed-bootstrap-peers.md) | [3d94dff](https://github.com/joaoalbertocsjunior/URACE/commit/3d94dff) |
| S123: Bootstrap node setup docs | [docs/sprints/2026-12-07-sprint-123-bootstrap-node-setup-docs.md](docs/sprints/2026-12-07-sprint-123-bootstrap-node-setup-docs.md) | [05381a9](https://github.com/joaoalbertocsjunior/URACE/commit/05381a9) |
| S124: urace status network | [docs/sprints/2026-12-07-sprint-124-urace-status-network.md](docs/sprints/2026-12-07-sprint-124-urace-status-network.md) | [7a46da6](https://github.com/joaoalbertocsjunior/URACE/commit/7a46da6) |
| S125: Peer health monitor reconnect | [docs/sprints/2026-12-07-sprint-125-peer-health-monitor-reconnect.md](docs/sprints/2026-12-07-sprint-125-peer-health-monitor-reconnect.md) | [c7578a1](https://github.com/joaoalbertocsjunior/URACE/commit/c7578a1) |
| S126: Two-node live discovery test | [docs/sprints/2026-12-07-sprint-126-two-node-live-discovery-test.md](docs/sprints/2026-12-07-sprint-126-two-node-live-discovery-test.md) | [f7c73fc](https://github.com/joaoalbertocsjunior/URACE/commit/f7c73fc) |
| S127: Cycle 9 release gate network | [docs/sprints/2026-12-07-sprint-127-cycle9-release-gate-network.md](docs/sprints/2026-12-07-sprint-127-cycle9-release-gate-network.md) | [34a6a0a](https://github.com/joaoalbertocsjunior/URACE/commit/34a6a0a) |

</details>

<details>
<summary>Cycle 10 — God File Decomposition (Sprints 128–132) ✅ Complete</summary>

**Arc:** `runtime_loop/mod.rs` is 3,588 lines (68% tests). `main.rs` is 1,986 lines. These files are navigable today only by people who wrote them. Before Cycle 11 adds more settlement wiring and Cycle 12 adds real executor integration, the files need to be split so each module has a single responsibility. This is not cleanup for its own sake — oversized files directly increase the risk of invariant regressions in the §62z and HMAC ledger paths.

**What is explicitly NOT being built in this cycle:**
- New features of any kind
- API changes visible to operators
- Settlement or executor wiring

### Structural impact

| File | Before | After |
|------|--------|-------|
| `runtime_loop/mod.rs` | 3,588 lines | ~1,100 lines (production) |
| `runtime_loop/tests/` | 0 (embedded in mod.rs) | ~2,443 lines in separate test file |
| `loop_context.rs` | 0 (embedded) | ~600 lines |
| `main.rs` | 1,986 lines | ~600 lines |
| `cli/` | 0 | ~1,300 lines across submodules |

### Sprint map

| Sprint | Extraction | Lines saved from mod.rs |
|--------|-----------|------------------------|
| 128 | `LoopContext` struct + `impl LoopContext::new` → `loop_context.rs` | ~576 |
| 129 | `#[cfg(test)] mod tests` block → `tests/runtime_loop_tests.rs` | ~2,443 |
| 130 | P2P dispatch helpers in `work_dispatch.rs` → `work_dispatch_p2p.rs` | ~180 |
| 131 | CLI handlers in `main.rs` → `cli/` submodules | ~1,350 |
| 132 | Compile-clean verification, dead-code sweep | 0 (validation only) |

### Cycle 10 completion criteria

```sh
cargo build --workspace  # zero warnings
cargo test --workspace   # all tests pass unchanged
wc -l core/crates/urace/src/runtime_loop/mod.rs  # < 1200
wc -l core/crates/urace/src/main.rs               # < 700
```

| Sprint | File | Commit |
|--------|------|--------|
| S128: Extract loop context module | [docs/sprints/2026-12-07-sprint-128-extract-loop-context-module.md](docs/sprints/2026-12-07-sprint-128-extract-loop-context-module.md) | [1d21ff2](https://github.com/joaoalbertocsjunior/URACE/commit/1d21ff2) |
| S129: Extract tests from runtime loop | [docs/sprints/2026-12-07-sprint-129-extract-tests-from-runtime-loop.md](docs/sprints/2026-12-07-sprint-129-extract-tests-from-runtime-loop.md) | [e5a1e79](https://github.com/joaoalbertocsjunior/URACE/commit/e5a1e79) |
| S130: Extract P2P dispatch module | [docs/sprints/2026-12-07-sprint-130-extract-p2p-dispatch-module.md](docs/sprints/2026-12-07-sprint-130-extract-p2p-dispatch-module.md) | [09edf73](https://github.com/joaoalbertocsjunior/URACE/commit/09edf73) |
| S131: Split main CLI modules | [docs/sprints/2026-12-07-sprint-131-split-main-cli-modules.md](docs/sprints/2026-12-07-sprint-131-split-main-cli-modules.md) | [8aa57a5](https://github.com/joaoalbertocsjunior/URACE/commit/8aa57a5) |
| S132: Refactor verification and cleanup | [docs/sprints/2026-12-07-sprint-132-refactor-verification-and-cleanup.md](docs/sprints/2026-12-07-sprint-132-refactor-verification-and-cleanup.md) | [dce7e0c](https://github.com/joaoalbertocsjunior/URACE/commit/dce7e0c) |

</details>

<details>
<summary>Cycle 11 — Real Settlement (Sprints 133–140) ✅ Complete</summary>

**Arc:** `LightningSettlementAdapter` with ldk-node is fully implemented behind `#[cfg(feature = "lightning")]` (255 lines in `lightning.rs`). `generate_invoice()` on `LightningRail` is a stub. `pay_live()` creates a disposable ldk-node per call. The `lightning` feature is not in defaults. This cycle makes Lightning settlement real: persistent node state, `SettlementManager` wiring, CLI pay command, and an env-gated two-node Regtest proof. EVM testnet deployment rounds out the rail coverage.

**What is explicitly NOT being built in this cycle:**
- OpenHands real executor (Cycle 12)
- Market clearing price (Cycle 13, needs live bids)
- Operator dashboard improvements (Cycle 14)

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G87: LightningRail creates disposable ldk-node per call | `pay_live()` lines 71–96 build and drop a node each settlement | 133 |
| G88: `generate_invoice()` is a stub | Returns `Err(NotConfigured)` unconditionally | 133 |
| G89: `lightning` not in default features | `lightning` absent from `[features] default` in `urace-settlement/Cargo.toml` | 133 |
| G90: `SettlementManager` has no `lightning_adapter` field | Only `managed_lightning: Option<ManagedLightningClient>` in `settlement_manager.rs` | 134 |
| G91: No CLI command to initiate Lightning payment | `urace settle` has no `lightning pay` subcommand | 135 |
| G92: No end-to-end ldk-node Regtest proof | Real invoice → payment → receipt never tested | 136 |
| G93: EVM testnet deployment not scripted | No `scripts/deploy_evm_testnet.sh`; operators cannot test EVM rail | 137 |
| G94: EVM testnet transfer not env-gated tested | `EVM_TESTNET_RPC` path exists in `evm.rs` but no CI-runnable proof | 138 |
| G95: §62z + settlement gate not adversarially tested together | Settlement tests use happy path only | 139 |
| G96: Settlement CI gate not in release-gate.yml | No `settlement-proof` job | 140 |

### Cycle 11 completion criteria

```sh
LIGHTNING_TESTNET=1 cargo test -p urace-settlement -- lightning_e2e_regtest
cargo test -p urace-settlement -- settlement_manager_lightning_wiring
cargo test -p urace -- settlement_authority_gate_combined
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S133: Lightning ldk-node activation | [docs/sprints/2026-12-07-sprint-133-lightning-ldk-node-activation.md](docs/sprints/2026-12-07-sprint-133-lightning-ldk-node-activation.md) | [af3acc4](https://github.com/joaoalbertocsjunior/URACE/commit/af3acc4) |
| S134: Lightning settlement manager wiring | [docs/sprints/2026-12-07-sprint-134-lightning-settlement-manager-wiring.md](docs/sprints/2026-12-07-sprint-134-lightning-settlement-manager-wiring.md) | [2cfb8dc](https://github.com/joaoalbertocsjunior/URACE/commit/2cfb8dc) |
| S135: Lightning invoice payment | [docs/sprints/2026-12-07-sprint-135-lightning-invoice-payment.md](docs/sprints/2026-12-07-sprint-135-lightning-invoice-payment.md) | [0cc9068](https://github.com/joaoalbertocsjunior/URACE/commit/0cc9068) |
| S136: Lightning E2E test env-gated | [docs/sprints/2026-12-07-sprint-136-lightning-e2e-test-env-gated.md](docs/sprints/2026-12-07-sprint-136-lightning-e2e-test-env-gated.md) | [710f0bc](https://github.com/joaoalbertocsjunior/URACE/commit/710f0bc) |
| S137: EVM Polygon testnet | [docs/sprints/2026-12-07-sprint-137-evm-polygon-testnet.md](docs/sprints/2026-12-07-sprint-137-evm-polygon-testnet.md) | [34c0a20](https://github.com/joaoalbertocsjunior/URACE/commit/34c0a20) |
| S138: EVM testnet transfer proof | [docs/sprints/2026-12-07-sprint-138-evm-testnet-transfer-proof.md](docs/sprints/2026-12-07-sprint-138-evm-testnet-transfer-proof.md) | [276277e](https://github.com/joaoalbertocsjunior/URACE/commit/276277e) |
| S139: Combined settlement authority gate | [docs/sprints/2026-12-07-sprint-139-combined-settlement-authority-gate.md](docs/sprints/2026-12-07-sprint-139-combined-settlement-authority-gate.md) | [5740a87](https://github.com/joaoalbertocsjunior/URACE/commit/5740a87) |
| S140: Cycle 11 release gate settlement | [docs/sprints/2026-12-07-sprint-140-cycle11-release-gate-settlement.md](docs/sprints/2026-12-07-sprint-140-cycle11-release-gate-settlement.md) | [e73fdea](https://github.com/joaoalbertocsjunior/URACE/commit/e73fdea) |

</details>

<details>
<summary>Cycle 12 — Real Executor End-to-End (Sprints 141–147) ✅ Complete</summary>

**Arc:** `OpenHandsExecutorAdapter` exists in `urace-executor` but `openhands_stub.rs` is what fires in tests. The Cycle 7 real executor runbook (`scripts/real_executor_test.sh`) requires a human. This cycle makes the full loop — goal dispatch → OpenHands real execution → quality score → requeue → UCR mint — testable in CI under env gating (`OPENHANDS_URL` + `ANTHROPIC_API_KEY`). Closes the gap between "architecturally complete" and "empirically proven with real code changes."

**What is explicitly NOT being built in this cycle:**
- P2P market price (Cycle 13)
- Contributor docs (Cycle 14)
- Security adversarial tests (Cycle 15)

### Gap closure map

| Gap | Root cause | Sprint |
|-----|-----------|--------|
| G97: OpenHands real dispatch never tested in CI | Only `MockOpenHandsServer` used in all test paths | 141 |
| G98: Quality score not validated on real code diff | `HeuristicQualityScorer` never sees real `lines_changed > 0` in test | 142 |
| G99: Requeue path not exercised with real executor | `pass_count` tracking and requeue never tested end-to-end | 143 |
| G100: UCR mint not tested with real code change | `credit()` path in real code-change scenario untested | 144 |
| G101: Real executor script tests only 1 scenario | `scripts/real_executor_test.sh` has single test; no summary report | 145 |
| G102: Result cache not validated under real execution | Cache hit performance and TTL not tested against real executor | 146 |
| G103: Executor proof not in CI release gate | No `executor-proof` job in `release-gate.yml` | 147 |

### Cycle 12 completion criteria

```sh
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-... \
  cargo test -p urace --features openhands_real -- real_executor_full_loop
cargo test -p urace -- result_cache_hit_under_10ms
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S141: OpenHands real integration harness | [docs/sprints/2026-12-07-sprint-141-openhands-real-integration-harness.md](docs/sprints/2026-12-07-sprint-141-openhands-real-integration-harness.md) | [6c5ae82](https://github.com/joaoalbertocsjunior/URACE/commit/6c5ae82) |
| S142: Quality score real code change | [docs/sprints/2026-12-07-sprint-142-quality-score-real-code-change.md](docs/sprints/2026-12-07-sprint-142-quality-score-real-code-change.md) | [fb37c2a](https://github.com/joaoalbertocsjunior/URACE/commit/fb37c2a) |
| S143: Requeue real repo | [docs/sprints/2026-12-07-sprint-143-requeue-real-repo.md](docs/sprints/2026-12-07-sprint-143-requeue-real-repo.md) | [1922199](https://github.com/joaoalbertocsjunior/URACE/commit/1922199) |
| S144: UCR mint real code change | [docs/sprints/2026-12-07-sprint-144-ucr-mint-real-code-change.md](docs/sprints/2026-12-07-sprint-144-ucr-mint-real-code-change.md) | [7c5def6](https://github.com/joaoalbertocsjunior/URACE/commit/7c5def6) |
| S145: Real executor test script upgrade | [docs/sprints/2026-12-07-sprint-145-real-executor-test-script-upgrade.md](docs/sprints/2026-12-07-sprint-145-real-executor-test-script-upgrade.md) | [c369e5b](https://github.com/joaoalbertocsjunior/URACE/commit/c369e5b) |
| S146: Result cache real executor | [docs/sprints/2026-12-07-sprint-146-result-cache-real-executor.md](docs/sprints/2026-12-07-sprint-146-result-cache-real-executor.md) | [7ae2481](https://github.com/joaoalbertocsjunior/URACE/commit/7ae2481) |
| S147: Cycle 12 release gate executor | [docs/sprints/2026-12-07-sprint-147-cycle12-release-gate-executor.md](docs/sprints/2026-12-07-sprint-147-cycle12-release-gate-executor.md) | [9b64d59](https://github.com/joaoalbertocsjunior/URACE/commit/9b64d59) |

</details>

<details>
<summary>Cycle 13 — P2P Market Intelligence (Sprints 148–153) ✅ Complete</summary>

**Arc:** With live peers available (Cycle 9), the market data that was absent at MVP is now real. This cycle activates the deferred intelligence layer: market clearing price from live bid medians, dynamic cost savings baseline replacing the compiled pricing table, DHT-backed feature search, peer reputation scoring from actual borrow outcomes, operator-defined goal templates, and multi-attestation threshold calibration from production data.

**What is explicitly NOT being built in this cycle:**
- Operator documentation improvements (Cycle 14)
- Security audit tests (Cycle 15)
- Stability load tests (Cycle 15)

### Sprint map

| Sprint | Capability activated | Key dependency |
|--------|---------------------|----------------|
| 148 | `WorkMarket::market_clearing_price()` median over live bids | Live peers (Cycle 9) |
| 149 | Dynamic cost savings baseline from live bid data | Sprint 148 |
| 150 | `urace feature search <query>` via Kademlia `find_value()` | Live DHT (Cycle 9) |
| 151 | Peer reputation score delta from actual borrow outcomes | Live peers (Cycle 9) |
| 152 | Operator-defined goal templates in config | None |
| 153 | Multi-attestation threshold calibration from live data | Live attestation data |

### Cycle 13 completion criteria

```sh
cargo test -p urace-work -- market_clearing_price_median_of_bids
cargo test -p urace-state -- feature_dht_store_on_append
cargo test -p urace -- dynamic_savings_baseline_from_live_bids
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S148: P2P market clearing price oracle | [docs/sprints/2026-12-07-sprint-148-p2p-market-clearing-price-oracle.md](docs/sprints/2026-12-07-sprint-148-p2p-market-clearing-price-oracle.md) | [13fcd28](https://github.com/joaoalbertocsjunior/URACE/commit/13fcd28) |
| S149: Dynamic cost savings baseline | [docs/sprints/2026-12-07-sprint-149-dynamic-cost-savings-baseline.md](docs/sprints/2026-12-07-sprint-149-dynamic-cost-savings-baseline.md) | [2dc1814](https://github.com/joaoalbertocsjunior/URACE/commit/2dc1814) |
| S150: DHT feature search | [docs/sprints/2026-12-07-sprint-150-dht-feature-search.md](docs/sprints/2026-12-07-sprint-150-dht-feature-search.md) | [c785317](https://github.com/joaoalbertocsjunior/URACE/commit/c785317) |
| S151: Peer reputation live calibration | [docs/sprints/2026-12-07-sprint-151-peer-reputation-live-calibration.md](docs/sprints/2026-12-07-sprint-151-peer-reputation-live-calibration.md) | [181d785](https://github.com/joaoalbertocsjunior/URACE/commit/181d785) |
| S152: Operator-defined goal templates | [docs/sprints/2026-12-07-sprint-152-operator-defined-goal-templates.md](docs/sprints/2026-12-07-sprint-152-operator-defined-goal-templates.md) | [a75f0df](https://github.com/joaoalbertocsjunior/URACE/commit/a75f0df) |
| S153: Attestation threshold calibration | [docs/sprints/2026-12-07-sprint-153-attestation-threshold-calibration.md](docs/sprints/2026-12-07-sprint-153-attestation-threshold-calibration.md) | [e1bef3e](https://github.com/joaoalbertocsjunior/URACE/commit/e1bef3e) |

</details>

<details>
<summary>Cycle 14 — Operator Experience (Sprints 154–159) ✅ Complete</summary>

**Arc:** A first-time contributor cannot be productive within 15 minutes. `urace network` has no peer browser UI. The TUI shows no network stats. `urace doctor` does not check network reachability or settlement rail. This cycle adds the contributor onboarding layer, the network visibility UI, and the operational completeness that makes URACE supportable as an OSS project.

**What is explicitly NOT being built in this cycle:**
- Adversarial security tests (Cycle 15)
- Load tests (Cycle 15)
- New protocol features

### Sprint map

| Sprint | Deliverable |
|--------|------------|
| 154 | `scripts/dev-setup.sh` + `CONTRIBUTING.md` with §62z summary and PR checklist |
| 155 | `urace network peers` subcommand: list discovered peers, latency, capabilities |
| 156 | TUI network stats panel: live peer count, borrow rate, NAT type |
| 157 | Operator error recovery: stuck-loop watchdog + actionable restart instructions |
| 158 | Advanced doctor: network reachability probe, settlement rail pre-flight check |
| 159 | External API and MCP tool documentation for third-party integrators |

### Cycle 14 completion criteria

```sh
bash scripts/dev-setup.sh   # exits 0 on Rust-installed system
test -f CONTRIBUTING.md && grep -q "§62z" CONTRIBUTING.md
urace network peers         # lists peers or "no peers discovered"
urace doctor --network      # checks reachability + settlement rail
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S154: Contributor setup script | [docs/sprints/2026-12-07-sprint-154-contributor-setup-script.md](docs/sprints/2026-12-07-sprint-154-contributor-setup-script.md) | [5bad694](https://github.com/joaoalbertocsjunior/URACE/commit/5bad694) |
| S155: Bootstrap discovery UI | [docs/sprints/2026-12-07-sprint-155-bootstrap-discovery-ui.md](docs/sprints/2026-12-07-sprint-155-bootstrap-discovery-ui.md) | [f223acf](https://github.com/joaoalbertocsjunior/URACE/commit/f223acf) |
| S156: TUI network stats panel | [docs/sprints/2026-12-07-sprint-156-tui-network-stats-panel.md](docs/sprints/2026-12-07-sprint-156-tui-network-stats-panel.md) | [b5346f5](https://github.com/joaoalbertocsjunior/URACE/commit/b5346f5) |
| S157: Operator error recovery | [docs/sprints/2026-12-07-sprint-157-operator-error-recovery.md](docs/sprints/2026-12-07-sprint-157-operator-error-recovery.md) | [0c859af](https://github.com/joaoalbertocsjunior/URACE/commit/0c859af) |
| S158: Advanced doctor | [docs/sprints/2026-12-07-sprint-158-advanced-doctor.md](docs/sprints/2026-12-07-sprint-158-advanced-doctor.md) | [0b1319a](https://github.com/joaoalbertocsjunior/URACE/commit/0b1319a) |
| S159: External API MCP documentation | [docs/sprints/2026-12-07-sprint-159-external-api-mcp-documentation.md](docs/sprints/2026-12-07-sprint-159-external-api-mcp-documentation.md) | [fe09cd5](https://github.com/joaoalbertocsjunior/URACE/commit/fe09cd5) |

</details>

<details>
<summary>Cycle 15 — Hardening and Completion (Sprints 160–163) ✅ Complete</summary>

**Arc:** The three structural gaps documented closed in CLAUDE.md (§62z bypass, ledger replay, settlement substitution) have no adversarial tests. Load at 10,000 cycles has never been measured. Five-node mesh stability over 24h simulated time has never been proven. Network partition recovery has never been tested. This cycle codifies the security invariants as falsifiable tests, proves the system holds under sustained load, and closes the final gaps before URACE can claim production readiness.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| No adversarial tests for §62z bypass, ledger replay, settlement substitution | 160 |
| No 10,000-cycle throughput and latency measurement | 161 |
| No 24h multi-node stability proof (5 nodes) | 162 |
| No network partition recovery test | 163 |

### Cycle 15 completion criteria

```sh
cargo test -p urace --test security_audit
cargo test -p urace --test load_10k_cycles -- --ignored
cargo test -p urace --test multinode_24h -- --ignored
cargo test -p urace-p2p -- partition_recovery_converges
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S160: Security audit financial paths | [docs/sprints/2026-12-07-sprint-160-security-audit-financial-paths.md](docs/sprints/2026-12-07-sprint-160-security-audit-financial-paths.md) | [2841707](https://github.com/joaoalbertocsjunior/URACE/commit/2841707) |
| S161: Load testing | [docs/sprints/2026-12-07-sprint-161-load-testing.md](docs/sprints/2026-12-07-sprint-161-load-testing.md) | [06463e6](https://github.com/joaoalbertocsjunior/URACE/commit/06463e6) |
| S162: 24h multinode stability | [docs/sprints/2026-12-07-sprint-162-24h-multinode-stability.md](docs/sprints/2026-12-07-sprint-162-24h-multinode-stability.md) | [b6e4cbf](https://github.com/joaoalbertocsjunior/URACE/commit/b6e4cbf) |
| S163: Network partition recovery | [docs/sprints/2026-12-07-sprint-163-network-partition-recovery.md](docs/sprints/2026-12-07-sprint-163-network-partition-recovery.md) | [a8312fe](https://github.com/joaoalbertocsjunior/URACE/commit/a8312fe) |

</details>

<details>
<summary>Cycle 16 — Fragment/Availability/Set-Composition Layer (Sprints 164–175) ✅ Complete</summary>

**Arc:** The feature economy — mint, borrow, distribute — existed as a design but lacked structural enforcement. A node holding feature shards could reconstruct without paying. A set could be priced below the sum of its parts. Borrow failures left partial state. This cycle adds the full enforcement layer: Shamir fragmentation, DHT shard storage, borrow-gated reassembly via HMAC-signed keys, SHA-384 availability proofs, atomic set borrow with rollback, CLI exposure, adversarial CI proofs, and plain-language documentation.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G114 — atoms indivisible; no N-of-M fragmentation | 164 |
| G115 — fragments local-only; no DHT storage | 165 |
| G116 — borrow is honor-system; no cryptographic proof of equity | 166 |
| G117 — partial-possession attack; reconstruction not gated on equity | 167 |
| G118 — borrowers blind-pay; no shard availability proof | 168 |
| G119 — no set composition API | 169 |
| G120 — set pricing allows bundle discount manipulation | 170 |
| G121 — no atomic set borrow with rollback | 171 |
| G122 — fragment/set layer unreachable from operator shell | 172 |
| G123 — security model untested under adversarial conditions | 173 |
| G124 — no CI coverage for fragment/set layer | 174 |
| G125 — feature economy layer undocumented | 175 |

### Cycle 16 completion criteria

```sh
cargo test -p urace-exchange -- fragment set_equity set_borrow_flow
cargo test -p urace --test feature_economy_adversarial
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S164: Fragment encoding model | [docs/sprints/2026-12-11-sprint-164-fragment-encoding-model.md](docs/sprints/2026-12-11-sprint-164-fragment-encoding-model.md) | [931785e](https://github.com/joaoalbertocsjunior/URACE/commit/931785e) |
| S165: Fragment DHT storage | [docs/sprints/2026-12-11-sprint-165-fragment-dht-storage.md](docs/sprints/2026-12-11-sprint-165-fragment-dht-storage.md) | [0064cb7](https://github.com/joaoalbertocsjunior/URACE/commit/0064cb7) |
| S166: Borrow-gated reassembly | [docs/sprints/2026-12-11-sprint-166-borrow-gated-reassembly.md](docs/sprints/2026-12-11-sprint-166-borrow-gated-reassembly.md) | [ecf4b22](https://github.com/joaoalbertocsjunior/URACE/commit/ecf4b22) |
| S167: Reconstruction prevention gate | [docs/sprints/2026-12-11-sprint-167-reconstruction-prevention-gate.md](docs/sprints/2026-12-11-sprint-167-reconstruction-prevention-gate.md) | [726fec8](https://github.com/joaoalbertocsjunior/URACE/commit/726fec8) |
| S168: Availability proof protocol | [docs/sprints/2026-12-11-sprint-168-availability-proof-protocol.md](docs/sprints/2026-12-11-sprint-168-availability-proof-protocol.md) | [2901fea](https://github.com/joaoalbertocsjunior/URACE/commit/2901fea) |
| S169: Set composition API | [docs/sprints/2026-12-11-sprint-169-set-composition-api.md](docs/sprints/2026-12-11-sprint-169-set-composition-api.md) | [81190b8](https://github.com/joaoalbertocsjunior/URACE/commit/81190b8) |
| S170: Set-level equity model | [docs/sprints/2026-12-11-sprint-170-set-level-equity-model.md](docs/sprints/2026-12-11-sprint-170-set-level-equity-model.md) | [6d2dc24](https://github.com/joaoalbertocsjunior/URACE/commit/6d2dc24) |
| S171: Set borrow flow | [docs/sprints/2026-12-11-sprint-171-set-borrow-flow.md](docs/sprints/2026-12-11-sprint-171-set-borrow-flow.md) | [84598ba](https://github.com/joaoalbertocsjunior/URACE/commit/84598ba) |
| S172: CLI feature economy | [docs/sprints/2026-12-11-sprint-172-cli-feature-economy.md](docs/sprints/2026-12-11-sprint-172-cli-feature-economy.md) | [78c6033](https://github.com/joaoalbertocsjunior/URACE/commit/78c6033) |
| S173: Adversarial feature economy | [docs/sprints/2026-12-11-sprint-173-adversarial-feature-economy.md](docs/sprints/2026-12-11-sprint-173-adversarial-feature-economy.md) | [287e1c4](https://github.com/joaoalbertocsjunior/URACE/commit/287e1c4) |
| S174: Cycle 16 CI gate | [docs/sprints/2026-12-11-sprint-174-cycle16-ci-gate.md](docs/sprints/2026-12-11-sprint-174-cycle16-ci-gate.md) | [f1124d6](https://github.com/joaoalbertocsjunior/URACE/commit/f1124d6) |
| S175: Feature economy documentation | [docs/sprints/2026-12-11-sprint-175-feature-economy-documentation.md](docs/sprints/2026-12-11-sprint-175-feature-economy-documentation.md) | [8c27219](https://github.com/joaoalbertocsjunior/URACE/commit/8c27219) |

</details>

<details>
<summary>Cycle 17 — Operator Intent + Economic Coherence (Sprints 176–183) ✅ Complete</summary>

**Arc:** URACE can route and execute work but operators cannot express intent in plain language, and the economic signals (cost savings, quality score, feature equity adoption) are recorded but inert — they never feed back into what gets worked on or how much gets minted. This cycle wires both: a freeform `urace propose` path that turns natural language into §62z-gated goals, a self-improvement loop that synthesises new goals from executor outcomes and failure patterns, and economic feedback that makes savings efficiency and quality score influence mint rate and yield.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G126 — `urace propose` is a stub; no NL-to-goal path | 176 |
| G127 — no AI task decomposition; no version/SLA encoding | 177 |
| G128 — executor output never synthesises new goals | 178 |
| G129 — repeated failures never create debug goals | 179 |
| G130 — goal priorities never updated from mint outcomes | 180 |
| G131 — cost savings and quality score inert; no mint modulation | 181 |
| G132 — feature equity adoption disconnected from goal priority; single-node market price degrades silently | 182 |
| G133 — Cycle 17 not in CI release gate | 183 |

### Cycle 17 completion criteria

```sh
cargo test -p urace --test propose_intent
cargo test -p urace --test outcome_synthesis
cargo test -p urace --test failure_mining
cargo test -p urace --test goal_learning
cargo test -p urace --test economic_feedback
cargo test -p urace --test equity_goal_priority
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S176: Wire urace propose | [docs/sprints/2026-12-12-sprint-176-wire-urace-propose.md](docs/sprints/2026-12-12-sprint-176-wire-urace-propose.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S177: Task decomposition | [docs/sprints/2026-12-12-sprint-177-task-decomposition.md](docs/sprints/2026-12-12-sprint-177-task-decomposition.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S178: Outcome goal synthesis | [docs/sprints/2026-12-12-sprint-178-outcome-goal-synthesis.md](docs/sprints/2026-12-12-sprint-178-outcome-goal-synthesis.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S179: Failure pattern mining | [docs/sprints/2026-12-12-sprint-179-failure-pattern-mining.md](docs/sprints/2026-12-12-sprint-179-failure-pattern-mining.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S180: Cross-cycle goal learning | [docs/sprints/2026-12-12-sprint-180-cross-cycle-goal-learning.md](docs/sprints/2026-12-12-sprint-180-cross-cycle-goal-learning.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S181: Economic feedback savings quality | [docs/sprints/2026-12-12-sprint-181-economic-feedback-savings-quality.md](docs/sprints/2026-12-12-sprint-181-economic-feedback-savings-quality.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S182: Equity goal priority market fallback | [docs/sprints/2026-12-12-sprint-182-equity-goal-priority-market-fallback.md](docs/sprints/2026-12-12-sprint-182-equity-goal-priority-market-fallback.md) | [774d3f3](https://github.com/joaoalbertocsjunior/URACE/commit/774d3f3) |
| S183: Cycle 17 CI gate | [docs/sprints/2026-12-12-sprint-183-cycle17-ci-gate.md](docs/sprints/2026-12-12-sprint-183-cycle17-ci-gate.md) | [c5dd28f](https://github.com/joaoalbertocsjunior/URACE/commit/c5dd28f) |

</details>

<details>
<summary>Cycle 18 — UX Wiring (Sprints 184–189) ✅ Complete</summary>

**Arc:** URACE has 48+ CLI commands, a TUI, and a web UI — but roughly a third of mutations silently fail ("not yet wired", "requires daemon"), the TUI polls cold state files every 500ms instead of subscribing to live events, and the web UI reads files rather than the live daemon. This cycle wires the full operator surface: daemon-dependent mutations through RuntimeHandle, work market and GitHub integrations, TUI and web UI live event streaming, §62z failure reasons in CLI help text.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G134 — product/blocker/milestone/inbox mutations silently fail | 184 |
| G135 — work market RPC and GitHub webhook not wired to daemon | 185 |
| G136 — TUI polls cold files; not live-subscribed to RuntimeEvents | 186 |
| G137 — web UI reads state files; no live daemon connection | 187 |
| G138 — §62z failures undocumented in CLI help; Python fallback in trial/update | 188 |
| G139 — Cycle 18 not in CI release gate | 189 |

### Cycle 18 completion criteria

```sh
cargo test -p urace --test cli_daemon_mutations
cargo test -p urace --test work_market_cli
cargo test -p urace --test tui_live_events
cargo test -p urace --test web_live
cargo test -p urace --test cli_help_authority
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S184: Wire daemon mutations | [docs/sprints/2026-12-12-sprint-184-wire-daemon-mutations.md](docs/sprints/2026-12-12-sprint-184-wire-daemon-mutations.md) | [b509eb8](https://github.com/joaoalbertocsjunior/URACE/commit/b509eb8) |
| S185: Wire work market GitHub | [docs/sprints/2026-12-12-sprint-185-wire-work-market-github.md](docs/sprints/2026-12-12-sprint-185-wire-work-market-github.md) | [17e0db5](https://github.com/joaoalbertocsjunior/URACE/commit/17e0db5) |
| S186: TUI live streaming | [docs/sprints/2026-12-12-sprint-186-tui-live-streaming.md](docs/sprints/2026-12-12-sprint-186-tui-live-streaming.md) | [d580606](https://github.com/joaoalbertocsjunior/URACE/commit/d580606) |
| S187: Web UI live daemon | [docs/sprints/2026-12-12-sprint-187-web-ui-live-daemon.md](docs/sprints/2026-12-12-sprint-187-web-ui-live-daemon.md) | [ae84d60](https://github.com/joaoalbertocsjunior/URACE/commit/ae84d60) |
| S188: CLI help authority Python removal | [docs/sprints/2026-12-12-sprint-188-cli-help-authority-python-removal.md](docs/sprints/2026-12-12-sprint-188-cli-help-authority-python-removal.md) | [9040d28](https://github.com/joaoalbertocsjunior/URACE/commit/9040d28) |
| S189: Cycle 18 CI gate | [docs/sprints/2026-12-12-sprint-189-cycle18-ci-gate.md](docs/sprints/2026-12-12-sprint-189-cycle18-ci-gate.md) | [442e248](https://github.com/joaoalbertocsjunior/URACE/commit/442e248) |

</details>

<details>
<summary>Cycle 19 — EVM + Lightning Production Rails (Sprints 190–196) ✅ Complete</summary>

**Arc:** Settlement rails exist architecturally but neither Lightning nor EVM has been validated against real testnet infrastructure. Lightning uses disposable nodes and 30s poll timeouts. EVM has no gas estimation, no receipt retry, and no testnet deployment path. This cycle makes both rails operator-deployable against real testnets: Strike/Voltage sandbox for Lightning, Polygon Mumbai or Sepolia for EVM. Closes with a combined §62z + adversarial proof covering both rails, rail substitution attack, and concurrent settlement.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G140 — Lightning testnet credentials never validated end-to-end | 190 |
| G141 — Lightning invoice → pay → ledger never proven on real testnet | 191 |
| G142 — EVM deployment limited to hardhat local; no testnet path | 192 |
| G143 — EVM receipt polling has no retry; no gas estimation | 193 |
| G144 — no operator UI for settlement rail selection | 194 |
| G145 — no combined §62z + adversarial proof for both rails | 195 |
| G146 — Cycle 19 not in CI release gate | 196 |

### Cycle 19 completion criteria

```sh
cargo test -p urace-settlement --test evm_production
cargo test -p urace --test settlement_combined_proof
cargo test -p urace --test settle_configure
# env-gated (run with secrets):
cargo test -p urace-settlement --test lightning_testnet
cargo test -p urace-settlement --test lightning_e2e_full
cargo test -p urace-settlement --test evm_deploy
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S190: Lightning persistent node testnet | [docs/sprints/2026-12-12-sprint-190-lightning-persistent-node-testnet.md](docs/sprints/2026-12-12-sprint-190-lightning-persistent-node-testnet.md) | [d929ff2](https://github.com/joaoalbertocsjunior/URACE/commit/d929ff2) |
| S191: Lightning E2E invoice pay ledger | [docs/sprints/2026-12-12-sprint-191-lightning-e2e-invoice-pay-ledger.md](docs/sprints/2026-12-12-sprint-191-lightning-e2e-invoice-pay-ledger.md) | [eaff800](https://github.com/joaoalbertocsjunior/URACE/commit/eaff800) |
| S192: EVM testnet contract deployment | [docs/sprints/2026-12-12-sprint-192-evm-testnet-contract-deployment.md](docs/sprints/2026-12-12-sprint-192-evm-testnet-contract-deployment.md) | [ed3455f](https://github.com/joaoalbertocsjunior/URACE/commit/ed3455f) |
| S193: EVM production nonce receipt | [docs/sprints/2026-12-12-sprint-193-evm-production-nonce-receipt.md](docs/sprints/2026-12-12-sprint-193-evm-production-nonce-receipt.md) | [627893a](https://github.com/joaoalbertocsjunior/URACE/commit/627893a) |
| S194: Settlement rail selection UI | [docs/sprints/2026-12-12-sprint-194-settlement-rail-selection-ui.md](docs/sprints/2026-12-12-sprint-194-settlement-rail-selection-ui.md) | [133d07a](https://github.com/joaoalbertocsjunior/URACE/commit/133d07a) |
| S195: Settlement combined proof | [docs/sprints/2026-12-12-sprint-195-settlement-combined-proof.md](docs/sprints/2026-12-12-sprint-195-settlement-combined-proof.md) | [61697fd](https://github.com/joaoalbertocsjunior/URACE/commit/61697fd) |
| S196: Cycle 19 CI gate | [docs/sprints/2026-12-12-sprint-196-cycle19-ci-gate.md](docs/sprints/2026-12-12-sprint-196-cycle19-ci-gate.md) | [e688f7c](https://github.com/joaoalbertocsjunior/URACE/commit/e688f7c) |

</details>

<details>
<summary>Cycle 20 — Real Network Genesis (Sprints 197–200) ✅ Complete</summary>

**Arc:** 196 sprints and zero external peers have ever connected. Every P2P proof is in-process or loopback. The P2P savings claim is architecturally complete and empirically void. This cycle deploys an actual bootstrap node, publishes a DNS TXT record, and proves the first real external peer discovery and cross-node borrow between separate machines.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G147 — no production bootstrap node; DNS TXT record not live | 197 |
| G148 — DNS seed path exists but no test with a real live TXT record | 198 |
| G149 — cross-node borrow never proven between separate machines | 199 |
| G150 — Cycle 20 proofs not in CI release gate | 200 |

### Cycle 20 completion criteria

```sh
cargo test -p urace -- bootstrap_node_starts_and_accepts_peers
# env-gated (requires live infra):
cargo test -p urace-p2p --test dns_seed_live -- --ignored
bash scripts/two_node_external_borrow.sh
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S197: Bootstrap node deploy | [docs/sprints/2026-12-13-sprint-197-bootstrap-node-deploy.md](docs/sprints/2026-12-13-sprint-197-bootstrap-node-deploy.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S198: DNS seed live validation | [docs/sprints/2026-12-13-sprint-198-dns-seed-live-validation.md](docs/sprints/2026-12-13-sprint-198-dns-seed-live-validation.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S199: External peer borrow proof | [docs/sprints/2026-12-13-sprint-199-external-peer-borrow-proof.md](docs/sprints/2026-12-13-sprint-199-external-peer-borrow-proof.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S200: Cycle 20 CI gate | [docs/sprints/2026-12-13-sprint-200-cycle20-ci-gate.md](docs/sprints/2026-12-13-sprint-200-cycle20-ci-gate.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 21 — LLM-Native Intent (Sprints 201–204) ✅ Complete</summary>

**Arc:** `IntentParser` is explicitly heuristic-only (no LLM call). Text outside the 8 known scope keywords produces useless goals. This cycle replaces the heuristic with a Claude API call, adds multi-turn intent refinement when confidence is low, and surfaces a `--dry-run` confirmation step in `urace propose` before goal creation.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G151 — `IntentParser` is heuristic-only; ambiguous NL fails silently | 201 |
| G152 — no confidence score or correction path for intent extraction | 202 |
| G153 — no operator confirmation before goal creation | 203 |
| G154 — Cycle 21 not in CI release gate | 204 |

### Cycle 21 completion criteria

```sh
cargo test -p urace-goals -- claude_intent_parser_extracts_ambiguous_text
cargo test -p urace-goals -- intent_requires_clarification_below_threshold
cargo test -p urace -- propose_dry_run_shows_extracted_intent
cargo test --workspace
```

| Sprint | File | Commit |
|--------|------|--------|
| S201: Claude intent parser | [docs/sprints/2026-12-13-sprint-201-claude-intent-parser.md](docs/sprints/2026-12-13-sprint-201-claude-intent-parser.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S202: Intent refinement | [docs/sprints/2026-12-13-sprint-202-intent-refinement.md](docs/sprints/2026-12-13-sprint-202-intent-refinement.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S203: Propose dry-run | [docs/sprints/2026-12-13-sprint-203-propose-dry-run.md](docs/sprints/2026-12-13-sprint-203-propose-dry-run.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S204: Cycle 21 CI gate | [docs/sprints/2026-12-13-sprint-204-cycle21-ci-gate.md](docs/sprints/2026-12-13-sprint-204-cycle21-ci-gate.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 22 — On-Chain Token Economics (Sprints 205–209) ✅ Complete</summary>

**Arc:** UCR tokens accumulate in a local HMAC-chained ledger with no cross-network value. This cycle deploys the UCR ERC20 contract to Polygon Sepolia, creates the §62z-gated bridge from local ledger to on-chain balance, and adds `urace token` subcommands (balance, withdraw, stake). Staking UCR as sybil collateral connects on-chain economics to routing trust.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G155 — no on-chain UCR ERC20 contract deployed | 205 |
| G156 — no ledger-to-chain bridge; `urace withdraw` does not exist | 206 |
| G157 — on-chain Transfer events not monitored; no reputation boost | 207 |
| G158 — `urace token` subcommand absent | 208 |
| G159 — Cycle 22 not in CI release gate | 209 |

### Cycle 22 completion criteria

```sh
cargo test -p urace-settlement -- ucr_erc20_contract_deploy
cargo test -p urace -- withdraw_denied_without_financial_ops_delegation
cargo test -p urace -- withdraw_happy_path_credits_onchain
cargo test --workspace
# env-gated (Sepolia):
cargo test -p urace-settlement --test evm_ucr_sepolia -- --ignored
```

| Sprint | File | Commit |
|--------|------|--------|
| S205: UCR ERC20 Sepolia | [docs/sprints/2026-12-13-sprint-205-ucr-erc20-sepolia.md](docs/sprints/2026-12-13-sprint-205-ucr-erc20-sepolia.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S206: urace withdraw | [docs/sprints/2026-12-13-sprint-206-urace-withdraw.md](docs/sprints/2026-12-13-sprint-206-urace-withdraw.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S207: Onchain transfer listener | [docs/sprints/2026-12-13-sprint-207-onchain-transfer-listener.md](docs/sprints/2026-12-13-sprint-207-onchain-transfer-listener.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S208: urace token subcommand | [docs/sprints/2026-12-13-sprint-208-urace-token-subcommand.md](docs/sprints/2026-12-13-sprint-208-urace-token-subcommand.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S209: Cycle 22 CI gate | [docs/sprints/2026-12-13-sprint-209-cycle22-ci-gate.md](docs/sprints/2026-12-13-sprint-209-cycle22-ci-gate.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 23 — Production Hardening (Sprints 210–214) ✅ Complete</summary>

**Arc:** Real OpenHands execution is human-runnable only. URACE has no Prometheus metrics. The bootstrap network is a single node. Operators download from source. This cycle adds the production observability layer, a 3-region bootstrap mesh, and pre-compiled binary releases via `cargo-dist` — the last of which removes the Rust build barrier for every new operator.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G160 — real OpenHands never runs in CI; human-only via `real_executor_test.sh` | 210 |
| G161 — no Prometheus metrics; no scrape endpoint | 211 |
| G162 — single bootstrap node; no regional redundancy | 212 |
| G163 — operators must build from source; no pre-compiled binaries | 213 |
| G164 — Cycle 23 not in CI release gate | 214 |

### Cycle 23 completion criteria

```sh
cargo test -p urace -- prometheus_metrics_scrape_returns_cycle_count
cargo test -p urace -- binary_release_artifacts_exist
bash scripts/deploy_bootstrap_node.sh --region eu
bash scripts/deploy_bootstrap_node.sh --region us
bash scripts/deploy_bootstrap_node.sh --region ap
cargo test --workspace
# advisory (requires OPENHANDS_URL secret):
cargo test -p urace --test openhands_real -- real_executor_full_loop
```

| Sprint | File | Commit |
|--------|------|--------|
| S210: Real OpenHands CI harness | [docs/sprints/2026-12-13-sprint-210-openhands-real-ci.md](docs/sprints/2026-12-13-sprint-210-openhands-real-ci.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S211: Prometheus metrics endpoint | [docs/sprints/2026-12-13-sprint-211-prometheus-metrics.md](docs/sprints/2026-12-13-sprint-211-prometheus-metrics.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S212: 3-region bootstrap mesh | [docs/sprints/2026-12-13-sprint-212-bootstrap-mesh.md](docs/sprints/2026-12-13-sprint-212-bootstrap-mesh.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S213: cargo-dist binary releases | [docs/sprints/2026-12-13-sprint-213-cargo-dist.md](docs/sprints/2026-12-13-sprint-213-cargo-dist.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S214: Cycle 23 CI gate | [docs/sprints/2026-12-13-sprint-214-cycle23-ci-gate.md](docs/sprints/2026-12-13-sprint-214-cycle23-ci-gate.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 25 — DRY/KISS Refactor (Sprints 215–218) ✅ Complete</summary>

**Arc:** Inserted before Cycle 24 to give the network effects work (marketplace, staking) a clean substrate. Specific targets: `AppendStore<T>` trait to unify three JSONL-append storage backends; `SettlementRail` trait to unify Lightning/EVM/ManagedLightning handlers (a 4th rail lands in Cycle 24); `TextExtractor` abstraction to share between `IntentParser` and `OutcomeMiner` (Cycle 21 adds an LLM backend that both should reuse); `work_dispatch.rs` Step extraction to bring it back under 650 lines.

**What this closes:**

| Target | Sprint |
|--------|--------|
| `AppendStore<T>` trait — unify feature_index, fragment_store, asset_registry (~600 dup lines) | 215 |
| `SettlementRail` trait — unify Lightning/EVM/ManagedLightning handlers | 216 |
| `TextExtractor` abstraction — share between IntentParser and OutcomeMiner | 217 |
| work_dispatch.rs Step extraction → < 650 lines + Cycle 25 CI gate | 218 |

### Cycle 25 completion criteria

```sh
cargo build --workspace  # zero warnings
cargo test --workspace   # all tests pass unchanged
wc -l core/crates/urace/src/runtime_loop/work_dispatch.rs  # < 650
# No settlement match arm duplication in settlement_manager.rs
grep -c "managed_lightning\|LightningRail\|EvmRail" core/crates/urace-settlement/src/settlement_manager.rs  # < before-count
```

| Sprint | File | Commit |
|--------|------|--------|
| S215: AppendStore trait | [docs/sprints/2026-12-13-sprint-215-append-store-trait.md](docs/sprints/2026-12-13-sprint-215-append-store-trait.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S216: Settlement rail trait | [docs/sprints/2026-12-13-sprint-216-settlement-rail-trait.md](docs/sprints/2026-12-13-sprint-216-settlement-rail-trait.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S217: Text extractor abstraction | [docs/sprints/2026-12-13-sprint-217-text-extractor-abstraction.md](docs/sprints/2026-12-13-sprint-217-text-extractor-abstraction.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S218: Work dispatch step extraction | [docs/sprints/2026-12-13-sprint-218-work-dispatch-step-extraction.md](docs/sprints/2026-12-13-sprint-218-work-dispatch-step-extraction.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 24 — Network Effects Activation (Sprints 219–222) ✅ Complete</summary>

**Arc:** With a live network (Cycle 20), LLM intent (Cycle 21), on-chain tokens (Cycle 22), production stability (Cycle 23), and a clean codebase (Cycle 25), the network effect infrastructure can be activated. A live capability marketplace lets operators browse real peers. Reputation staking creates economic skin-in-the-game for routing trust. Mainnet Lightning settlement makes the financial layer real.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G165 — no live capability marketplace; `urace market` unreachable without live daemon | 219 |
| G166 — reputation staking is design-only; `urace token stake` absent | 220 |
| G167 — no mainnet Lightning path; testnet only | 221 |
| G168 — Cycle 24 not in CI release gate | 222 |

### Cycle 24 completion criteria

```sh
cargo test -p urace -- market_browse_returns_live_peers
cargo test -p urace -- stake_increases_routing_priority
cargo test -p urace -- mainnet_lightning_health_check_returns_ready
cargo test --workspace
# advisory (requires LIGHTNING_MAINNET secret):
cargo test -p urace-settlement --test lightning_mainnet -- --ignored
```

| Sprint | File | Commit |
|--------|------|--------|
| S219: Capability marketplace | [docs/sprints/2026-12-13-sprint-219-capability-marketplace.md](docs/sprints/2026-12-13-sprint-219-capability-marketplace.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S220: Reputation staking | [docs/sprints/2026-12-13-sprint-220-reputation-staking.md](docs/sprints/2026-12-13-sprint-220-reputation-staking.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S221: Mainnet Lightning | [docs/sprints/2026-12-13-sprint-221-mainnet-lightning.md](docs/sprints/2026-12-13-sprint-221-mainnet-lightning.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |
| S222: Cycle 24 CI gate | [docs/sprints/2026-12-13-sprint-222-cycle24-ci-gate.md](docs/sprints/2026-12-13-sprint-222-cycle24-ci-gate.md) | [3025ae5](https://github.com/joaoalbertocsjunior/URACE/commit/3025ae5) |

</details>

<details>
<summary>Cycle 43 — Executor Unavailability Hardening (Sprints 295–299) ✅ Complete</summary>

**Arc:** Executor Unavailability Hardening — request timeout, proactive token budget, per-class events, resilience config block.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G185 — OpenHands adapter has no request timeout; hung tasks hold dispatch slots | 295 |
| G186 — Token budget not checked proactively before dispatch; reactive 429 only | 296 |
| G187 — ExecutorUnavailable events not emitted per class | 297 |
| G188 — Circuit breaker threshold and retry stages hardcoded, not in config | 298 |
| G189 — Cycle 43 not in CI release gate | 299 |

| Sprint | File | Commit |
|--------|------|--------|
| S295: OpenHands request timeout | [docs/sprints/2026-12-13-sprint-295-openhands-request-timeout.md](docs/sprints/2026-12-13-sprint-295-openhands-request-timeout.md) | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) |
| S296: Proactive token budget | [docs/sprints/2026-12-13-sprint-296-proactive-token-budget.md](docs/sprints/2026-12-13-sprint-296-proactive-token-budget.md) | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) |
| S297: Executor unavailable events | [docs/sprints/2026-12-13-sprint-297-executor-unavailable-events.md](docs/sprints/2026-12-13-sprint-297-executor-unavailable-events.md) | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) |
| S298: Resilience config block | [docs/sprints/2026-12-13-sprint-298-resilience-config-block.md](docs/sprints/2026-12-13-sprint-298-resilience-config-block.md) | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) |
| S299: Cycle 43 CI gate | [docs/sprints/2026-12-13-sprint-299-cycle-43-ci-gate.md](docs/sprints/2026-12-13-sprint-299-cycle-43-ci-gate.md) | [4ac571e](https://github.com/joaoalbertocambauva/URACE/commit/4ac571e) |

</details>

<details>
<summary>Cycle 44 — Auto-tuning & Market Intelligence (Sprints 300–306) ✅ Complete</summary>

**Arc:** Auto-tuning & Market Intelligence — AutoTuneConfig, adaptive quality/timeout/concurrency, market price → goal priority.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G190 — `AutoTuneConfig` block absent; no per-axis toggles for adaptive parameters | 300 |
| G191 — `quality_threshold` is static; not adaptive to observed score distribution | 301 |
| G192 — `stuck_goal_timeout` and `max_concurrent_tasks` are static defaults | 302 |
| G193 — WorkMarket market price not wired into goal priority | 303 |
| G194 — AutoTuner decay and prior_weight hardcoded, not configurable | 304 |
| G195 — Hardcoded constants not in config: output max_bytes, bid rate, intent confidence threshold | 305 |
| G196 — Cycle 44 not in CI release gate | 306 |

| Sprint | File | Commit |
|--------|------|--------|
| S300: AutoTuneConfig block | [docs/sprints/2026-12-13-sprint-300-auto-tune-config-block.md](docs/sprints/2026-12-13-sprint-300-auto-tune-config-block.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S301: Adaptive quality threshold | [docs/sprints/2026-12-13-sprint-301-adaptive-quality-threshold.md](docs/sprints/2026-12-13-sprint-301-adaptive-quality-threshold.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S302: Adaptive timeout + concurrency | [docs/sprints/2026-12-13-sprint-302-adaptive-timeout-concurrency.md](docs/sprints/2026-12-13-sprint-302-adaptive-timeout-concurrency.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S303: Market price → goal priority | [docs/sprints/2026-12-13-sprint-303-market-price-goal-priority.md](docs/sprints/2026-12-13-sprint-303-market-price-goal-priority.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S304: AutoTuner config | [docs/sprints/2026-12-13-sprint-304-auto-tuner-config.md](docs/sprints/2026-12-13-sprint-304-auto-tuner-config.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S305: Hardcoded constants to config | [docs/sprints/2026-12-13-sprint-305-hardcoded-constants-to-config.md](docs/sprints/2026-12-13-sprint-305-hardcoded-constants-to-config.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |
| S306: Cycle 44 CI gate | [docs/sprints/2026-12-13-sprint-306-cycle-44-ci-gate.md](docs/sprints/2026-12-13-sprint-306-cycle-44-ci-gate.md) | [3767d7a](https://github.com/joaoalbertocambauva/URACE/commit/3767d7a) |

</details>

<details>
<summary>Cycle 45 — Intent Resilience & Semantic Safety (Sprints 307–311) ✅ Complete</summary>

**Arc:** Intent Resilience & Semantic Safety — fallback LLM, LLMApi adapter, semantic injection detection, per-class input sanitization.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G197 — Intent parser falls directly to heuristic on API failure; no fallback LLM endpoint | 307 |
| G198 — `ExecutorClass::LLMApi` has no live adapter registered | 308 |
| G199 — Semantic injection not detected in string field values of executor outputs | 309 |
| G200 — Goal-derived executor inputs not sanitized per class before dispatch | 310 |
| G201 — Cycle 45 not in CI release gate | 311 |

| Sprint | File | Commit |
|--------|------|--------|
| S307: Fallback LLM intent | [docs/sprints/2026-12-13-sprint-307-fallback-llm-intent.md](docs/sprints/2026-12-13-sprint-307-fallback-llm-intent.md) | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) |
| S308: LLM API executor adapter | [docs/sprints/2026-12-13-sprint-308-llm-api-executor-adapter.md](docs/sprints/2026-12-13-sprint-308-llm-api-executor-adapter.md) | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) |
| S309: Semantic injection detection | [docs/sprints/2026-12-13-sprint-309-semantic-injection-detection.md](docs/sprints/2026-12-13-sprint-309-semantic-injection-detection.md) | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) |
| S310: Input sanitizer per-class | [docs/sprints/2026-12-13-sprint-310-input-sanitizer-per-class.md](docs/sprints/2026-12-13-sprint-310-input-sanitizer-per-class.md) | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) |
| S311: Cycle 45 CI gate | [docs/sprints/2026-12-13-sprint-311-cycle-45-ci-gate.md](docs/sprints/2026-12-13-sprint-311-cycle-45-ci-gate.md) | [4a0c838](https://github.com/joaoalbertocambauva/URACE/commit/4a0c838) |

</details>

<details>
<summary>Cycle 46 — Infrastructure Gaps (Sprints 312–321) ✅ Complete</summary>

**Arc:** Infrastructure Gaps — urace-config crate, replayability, audit export, OTel bridge, in-toto chain, feature registration, anti-thrashing, P2P market KPI, schema migration.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G202 — `urace-config` shared crate absent | 312 |
| G203 — `SettlementJournalReader` absent | 312 |
| G204 — No journal-driven replayability | 313 |
| G205 — No audit log export | 314 |
| G206 — OTel spans not enriched with provenance fields | 315 |
| G207 — `TriggerChain` not bridged to in-toto supply chain link sequence | 316 |
| G208 — LangGraph/Mesh-LLM/Olas adapters not registered in `ExecutorRegistry` | 317 |
| G209 — Auto-tune has no anti-thrashing mechanism | 318 |
| G210 — No P2P market KPI command | 319 |
| G211 — JSONL schema versioning absent | 320 |
| G212 — New `RuntimeConfig` blocks lack explicit `#[serde(default)]` audit | 320 |
| G220 — Cycle 46 not in CI release gate | 321 |

| Sprint | File | Commit |
|--------|------|--------|
| S312: urace-config shared crate | [docs/sprints/2026-12-13-sprint-312-urace-config-shared-crate.md](docs/sprints/2026-12-13-sprint-312-urace-config-shared-crate.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S313: Replayability | [docs/sprints/2026-12-13-sprint-313-replayability.md](docs/sprints/2026-12-13-sprint-313-replayability.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S314: Audit log export | [docs/sprints/2026-12-13-sprint-314-audit-log-export.md](docs/sprints/2026-12-13-sprint-314-audit-log-export.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S315: OTel provenance bridge | [docs/sprints/2026-12-13-sprint-315-otel-provenance-bridge.md](docs/sprints/2026-12-13-sprint-315-otel-provenance-bridge.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S316: in-toto trigger chain bridge | [docs/sprints/2026-12-13-sprint-316-intoto-trigger-chain-bridge.md](docs/sprints/2026-12-13-sprint-316-intoto-trigger-chain-bridge.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S317: Feature-gated class registration | [docs/sprints/2026-12-13-sprint-317-feature-gated-class-registration.md](docs/sprints/2026-12-13-sprint-317-feature-gated-class-registration.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S318: Auto-tune anti-thrashing | [docs/sprints/2026-12-13-sprint-318-auto-tune-anti-thrashing.md](docs/sprints/2026-12-13-sprint-318-auto-tune-anti-thrashing.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S319: P2P market KPI | [docs/sprints/2026-12-13-sprint-319-p2p-market-kpi.md](docs/sprints/2026-12-13-sprint-319-p2p-market-kpi.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S320: Schema versioning + migration | [docs/sprints/2026-12-13-sprint-320-schema-versioning-migration.md](docs/sprints/2026-12-13-sprint-320-schema-versioning-migration.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |
| S321: Cycle 46 CI gate | [docs/sprints/2026-12-13-sprint-321-cycle-46-ci-gate.md](docs/sprints/2026-12-13-sprint-321-cycle-46-ci-gate.md) | [a90021a](https://github.com/joaoalbertocambauva/URACE/commit/a90021a) |

</details>

<details>
<summary>Cycle 47 — Agnostic Executor + AIAgent Hybrid (Sprints 322–329) ✅ Complete</summary>

**Arc:** Agnostic Executor + AIAgent Hybrid — Executor trait, ClaudeAgentAdapter, CodexAdapter, capability profiles, HybridAIAgentRouter, scope pinning, LLMApi agnostic router.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G213 — No agnostic `Executor` trait | 322 |
| G214 — `ClaudeAgentAdapter` absent | 323 |
| G215 — `CodexAdapter` absent | 324 |
| G216 — No `AgentCapabilityProfile` | 325 |
| G217 — `HybridAIAgentRouter` absent | 326 |
| G218 — No per-scope executor class pinning | 327 |
| G219 — LLMApi class has no agnostic multi-backend adapter | 328 |
| G221 — Cycle 47 not in CI release gate | 329 |

| Sprint | File | Commit |
|--------|------|--------|
| S322: Executor trait agnostic interface | [docs/sprints/2026-12-13-sprint-322-executor-trait-agnostic-interface.md](docs/sprints/2026-12-13-sprint-322-executor-trait-agnostic-interface.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S323: Claude agent adapter | [docs/sprints/2026-12-13-sprint-323-claude-agent-adapter.md](docs/sprints/2026-12-13-sprint-323-claude-agent-adapter.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S324: Codex adapter | [docs/sprints/2026-12-13-sprint-324-codex-adapter.md](docs/sprints/2026-12-13-sprint-324-codex-adapter.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S325: Agent capability profiles | [docs/sprints/2026-12-13-sprint-325-agent-capability-profiles.md](docs/sprints/2026-12-13-sprint-325-agent-capability-profiles.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S326: Hybrid AI agent router | [docs/sprints/2026-12-13-sprint-326-hybrid-ai-agent-router.md](docs/sprints/2026-12-13-sprint-326-hybrid-ai-agent-router.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S327: Per-scope executor pinning | [docs/sprints/2026-12-13-sprint-327-per-scope-executor-pinning.md](docs/sprints/2026-12-13-sprint-327-per-scope-executor-pinning.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S328: LLM API agnostic adapter | [docs/sprints/2026-12-13-sprint-328-llm-api-agnostic-adapter.md](docs/sprints/2026-12-13-sprint-328-llm-api-agnostic-adapter.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |
| S329: Cycle 47 CI gate | [docs/sprints/2026-12-13-sprint-329-cycle-47-ci-gate.md](docs/sprints/2026-12-13-sprint-329-cycle-47-ci-gate.md) | [22dfd6d](https://github.com/joaoalbertocambauva/URACE/commit/22dfd6d) |

</details>

---

## Post-MVP / Deferred

These items were scoped, discussed, or partially built but are explicitly deferred until after the MVP milestone (Cycle 8 complete). They represent genuine rabbit holes for MVP.

| Sprint | Title | Why deferred |
|--------|-------|-------------|
| 87 | NAT traversal / STUN | No live network; zero peers to discover |
| 89 | P2P market clearing price | Requires live peers to have meaning; pricing model works for MVP without it |
| 97 | Operator-defined goal templates | Nice-to-have; stub planner + demo-repo goals are sufficient for demo |
| 98 | Audit log CLI reader | Telemetry command (Sprint 119) covers the same operator need more directly |
| 101 | Feature index DHT-searchable | Requires live network; local asset registry covers single-node and gossip path covers two-node |
| — | DHT-backed sybil registry | Structural fix for cross-node sybil resistance; requires production network data |
| — | Cross-node distributed sybil | Same: requires live network; collateral gating is the in-place deterrent |
| — | TUI improvements | Not blocking any MVP claim; operators can use `urace status` and `urace telemetry` |
| — | Peer reputation scoring refinements | Requires statistical peer population; not meaningful pre-network |
| — | Multi-attestation threshold tuning | 2-of-3 logic complete; tuning requires production attestation data |

---

## Planned

<details>
<summary>Cycle 26 — Governance Kernel Activation (Sprints 223–226) 🔲 Planned</summary>

**Arc:** `ReconciliationEngine`, `AcceptedStateResolver`, and `EvidenceAdmissibilityPipeline` exist as polished libraries with zero call sites in the production execution path. P2P and OpenHands paths in `work_dispatch.rs` bypass acceptance entirely. This cycle wires all three into every execution path and proves them adversarially. Without this, URACE's governance-first architectural claim is never exercised.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G169 — ReconciliationEngine not wired in work_dispatch.rs (all paths) | 223 |
| G170 — AcceptedStateResolver skipped on P2P and OpenHands paths | 224 |
| G171 — EvidenceAdmissibilityPipeline unreachable from P2P/OpenHands | 225 |
| G172 — Governance kernel adversarial E2E proof + CI gate | 226 |

| Sprint | File | Commit |
|--------|------|--------|
| S223: Wire ReconciliationEngine | [docs/sprints/2026-12-13-sprint-223-reconciliation-engine-wired.md](docs/sprints/2026-12-13-sprint-223-reconciliation-engine-wired.md) | — |
| S224: Wire AcceptedStateResolver (all paths) | [docs/sprints/2026-12-13-sprint-224-accepted-state-all-paths.md](docs/sprints/2026-12-13-sprint-224-accepted-state-all-paths.md) | — |
| S225: Wire EvidenceAdmissibilityPipeline (all paths) | [docs/sprints/2026-12-13-sprint-225-evidence-admissibility-all-paths.md](docs/sprints/2026-12-13-sprint-225-evidence-admissibility-all-paths.md) | — |
| S226: Governance kernel adversarial proof + CI gate | [docs/sprints/2026-12-13-sprint-226-governance-kernel-adversarial-proof.md](docs/sprints/2026-12-13-sprint-226-governance-kernel-adversarial-proof.md) | — |

</details>

<details>
<summary>Cycle 27 — Crash Recovery & Lifecycle Completeness (Sprints 227–229) 🔲 Planned</summary>

**Arc:** The daemon has no mechanism to resume an in-flight cycle after a crash. `LifecycleFailureMode` has 6 of 10 required variants from plan.md. `GoalStore` can produce duplicate goals from a replayed journal on restart. This cycle makes the daemon crash-safe and the lifecycle failure model complete.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G173 — No crash recovery; LoopContext.new() reads cycle_count only | 227 |
| G174 — LifecycleFailureMode has 6/10 variants; 4 missing from plan.md | 228 |
| G175 — GoalStore not idempotent on restart; duplicate goals possible | 229 |

| Sprint | File | Commit |
|--------|------|--------|
| S227: In-flight cycle checkpoint + daemon restart recovery | [docs/sprints/2026-12-13-sprint-227-crash-recovery-checkpoint.md](docs/sprints/2026-12-13-sprint-227-crash-recovery-checkpoint.md) | — |
| S228: Complete LifecycleFailureMode to 10 variants | [docs/sprints/2026-12-13-sprint-228-lifecycle-failure-10-variants.md](docs/sprints/2026-12-13-sprint-228-lifecycle-failure-10-variants.md) | — |
| S229: GoalStore idempotency on restart | [docs/sprints/2026-12-13-sprint-229-goalstore-idempotency.md](docs/sprints/2026-12-13-sprint-229-goalstore-idempotency.md) | — |

</details>

<details>
<summary>Cycle 28 — Goal Provenance (Sprints 230–232) 🔲 Planned</summary>

**Arc:** `Goal` struct at `urace-goals/src/goal.rs:53` has no provenance fields. No goal can be traced to its creating intent, authorizing authority grant, or accepting evidence record. This cycle adds full provenance tracing from goal creation through acceptance, plus a `urace goals trace` command.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G176 — Goal struct missing created_by, intent_id, parent_goal_id, evidence_record_ids, authority_grant_id | 230 |
| G177 — No GoalCreatedByIntent / GoalAcceptedByEvidence journal events | 231 |
| G178 — No `urace goals trace` provenance command | 232 |

| Sprint | File | Commit |
|--------|------|--------|
| S230: Goal struct provenance fields + journal migration | [docs/sprints/2026-12-13-sprint-230-goal-provenance-fields.md](docs/sprints/2026-12-13-sprint-230-goal-provenance-fields.md) | — |
| S231: Goal provenance journal events | [docs/sprints/2026-12-13-sprint-231-goal-provenance-journal-events.md](docs/sprints/2026-12-13-sprint-231-goal-provenance-journal-events.md) | — |
| S232: `urace goals trace` command | [docs/sprints/2026-12-13-sprint-232-goals-trace-command.md](docs/sprints/2026-12-13-sprint-232-goals-trace-command.md) | — |

</details>

<details>
<summary>Cycle 29 — KPI, Metrics & ROI (Sprints 233–236) 🔲 Planned</summary>

**Arc:** `AutoGoalEngine::suggest_goals()` takes only `sources_count`, `failed_syncs`, `pending_work` — no product metrics. `KpiDashboard` exists but is never auto-populated from attached sources. No ROI tracking exists. This cycle makes URACE's improvement loop demonstrably value-producing with real KPI data.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G179 — AutoGoalEngine takes no product metrics; KpiDashboard never auto-populated | 233 |
| G180 — GoalTemplate.target_metric is an unbound string; no KPI validation | 234 |
| G181 — No ROI ledger; no before/after cost or quality tracking | 235 |
| G182 — Cycle 29 not in CI release gate | 236 |

| Sprint | File | Commit |
|--------|------|--------|
| S233: KPI auto-ingestion pipeline | [docs/sprints/2026-12-13-sprint-233-kpi-auto-ingestion.md](docs/sprints/2026-12-13-sprint-233-kpi-auto-ingestion.md) | — |
| S234: Goal template KPI binding | [docs/sprints/2026-12-13-sprint-234-goal-template-kpi-binding.md](docs/sprints/2026-12-13-sprint-234-goal-template-kpi-binding.md) | — |
| S235: ROI ledger | [docs/sprints/2026-12-13-sprint-235-roi-ledger.md](docs/sprints/2026-12-13-sprint-235-roi-ledger.md) | — |
| S236: Metrics command suite + Cycle 29 CI gate | [docs/sprints/2026-12-13-sprint-236-metrics-command-suite-cycle29-gate.md](docs/sprints/2026-12-13-sprint-236-metrics-command-suite-cycle29-gate.md) | — |

</details>

<details>
<summary>Cycle 30 — Autonomous Product Intelligence (Sprints 237–241) 🔲 Planned</summary>

**Arc:** URACE should autonomously and continuously improve an attached product without operator intent input. This cycle wires product state inspection, external signal ingestion, and an accepted-state→goal feedback loop so the daemon generates meaningful improvement goals entirely from product data.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G183 — No product state inspector; AutoGoalEngine blind to accepted state | 237 |
| G184 — AutoGoalEngine does not read product state to generate goals | 238 |
| G185 — No external signal ingestion (error rates, latency, test failures) | 239 |
| G186 — Accepted state changes do not generate follow-on goals | 240 |
| G187 — Autonomous daemon E2E proof + Cycle 30 CI gate | 241 |

| Sprint | File | Commit |
|--------|------|--------|
| S237: Product state inspector | [docs/sprints/2026-12-13-sprint-237-product-state-inspector.md](docs/sprints/2026-12-13-sprint-237-product-state-inspector.md) | — |
| S238: AutoGoalEngine reads product state | [docs/sprints/2026-12-13-sprint-238-auto-goals-from-product-state.md](docs/sprints/2026-12-13-sprint-238-auto-goals-from-product-state.md) | — |
| S239: External signal ingestion | [docs/sprints/2026-12-13-sprint-239-external-signal-ingestion.md](docs/sprints/2026-12-13-sprint-239-external-signal-ingestion.md) | — |
| S240: Accepted-state → auto-goal feedback | [docs/sprints/2026-12-13-sprint-240-accepted-state-auto-goal-feedback.md](docs/sprints/2026-12-13-sprint-240-accepted-state-auto-goal-feedback.md) | — |
| S241: Autonomous daemon E2E proof + Cycle 30 CI gate | [docs/sprints/2026-12-13-sprint-241-autonomous-daemon-e2e-proof-cycle30-gate.md](docs/sprints/2026-12-13-sprint-241-autonomous-daemon-e2e-proof-cycle30-gate.md) | — |

</details>

<details>
<summary>Cycle 31 — OpenTelemetry Activation (Sprints 242–245) 🔲 Planned</summary>

**Arc:** OTel crates are declared in `core/Cargo.toml:100–103` and `urace/Cargo.toml:29–32` but wired to nothing. No lifecycle transition emits a span. This cycle wires OTel spans through all production paths: lifecycle, P2P, settlement, and governance/authority.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G188 — OTel declared but not wired; dispatch/quality/acceptance/settlement have no spans | 242 |
| G189 — P2P routing and settlement paths have no OTel spans | 243 |
| G190 — Governance and §62z authority paths have no OTel spans | 244 |
| G191 — No `urace traces` command; no OTel export CLI + Cycle 31 CI gate | 245 |

| Sprint | File | Commit |
|--------|------|--------|
| S242: OTel lifecycle spans | [docs/sprints/2026-12-13-sprint-242-otel-lifecycle-spans.md](docs/sprints/2026-12-13-sprint-242-otel-lifecycle-spans.md) | — |
| S243: OTel P2P and settlement spans | [docs/sprints/2026-12-13-sprint-243-otel-p2p-settlement-spans.md](docs/sprints/2026-12-13-sprint-243-otel-p2p-settlement-spans.md) | — |
| S244: OTel governance and authority spans | [docs/sprints/2026-12-13-sprint-244-otel-governance-authority-spans.md](docs/sprints/2026-12-13-sprint-244-otel-governance-authority-spans.md) | — |
| S245: `urace traces` command + Cycle 31 CI gate | [docs/sprints/2026-12-13-sprint-245-urace-traces-command-cycle31-gate.md](docs/sprints/2026-12-13-sprint-245-urace-traces-command-cycle31-gate.md) | — |

</details>

<details>
<summary>Cycle 32 — OpenHands Hardening (Sprints 246–248) 🔲 Planned</summary>

**Arc:** plan.md Tier 1 requires OpenHands adapter to enforce layer-diff rules, baseline branch isolation, and a working native fallback executor. `urace trial` is a stub. This cycle completes the plan.md Tier 1 OpenHands contract.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G192 — OpenHands adapter does not enforce URACE layer-diff rules | 246 |
| G193 — No baseline branch isolation; executor can modify governance layer files | 247 |
| G194 — Native fallback executor is an echo stub; `urace trial` is a stub + Cycle 32 CI gate | 248 |

| Sprint | File | Commit |
|--------|------|--------|
| S246: URACE layer-diff enforcement | [docs/sprints/2026-12-13-sprint-246-urace-layer-diff-enforcement.md](docs/sprints/2026-12-13-sprint-246-urace-layer-diff-enforcement.md) | — |
| S247: Baseline branch isolation | [docs/sprints/2026-12-13-sprint-247-baseline-branch-isolation.md](docs/sprints/2026-12-13-sprint-247-baseline-branch-isolation.md) | — |
| S248: Native fallback executor + Cycle 32 CI gate | [docs/sprints/2026-12-13-sprint-248-native-fallback-executor-cycle32-gate.md](docs/sprints/2026-12-13-sprint-248-native-fallback-executor-cycle32-gate.md) | — |

</details>

<details>
<summary>Cycle 33 — Cedar/OPA Policy Adapter (Sprints 249–251) 🔲 Planned</summary>

**Arc:** plan.md Tier 2 specifies Cedar and OPA as the two policy engine adapters for the `PolicyStore` trait. Neither is implemented. This cycle delivers both adapters, a runtime switcher, and CI verification that both pass the §62z authority gate tests.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G195 — Cedar policy adapter for PolicyStore trait not implemented | 249 |
| G196 — OPA policy adapter not implemented | 250 |
| G197 — No runtime policy engine switcher + Cycle 33 CI gate | 251 |

| Sprint | File | Commit |
|--------|------|--------|
| S249: Cedar policy adapter | [docs/sprints/2026-12-13-sprint-249-cedar-policy-adapter.md](docs/sprints/2026-12-13-sprint-249-cedar-policy-adapter.md) | — |
| S250: OPA policy adapter | [docs/sprints/2026-12-13-sprint-250-opa-policy-adapter.md](docs/sprints/2026-12-13-sprint-250-opa-policy-adapter.md) | — |
| S251: Policy engine switcher + Cycle 33 CI gate | [docs/sprints/2026-12-13-sprint-251-policy-engine-switcher-cycle33-gate.md](docs/sprints/2026-12-13-sprint-251-policy-engine-switcher-cycle33-gate.md) | — |

</details>

<details>
<summary>Cycle 34 — in-toto + Sigstore Provenance (Sprints 252–254) 🔲 Planned</summary>

**Arc:** plan.md Tier 2 specifies in-toto attestation and Sigstore as the cryptographic provenance layer. Neither is implemented. This cycle delivers both, wired into the evidence admissibility pipeline so that in-toto attestations count as `DeterministicTest`-level evidence.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G198 — in-toto attestation generator not implemented | 252 |
| G199 — Sigstore verifier not implemented | 253 |
| G200 — Provenance chain proof + Cycle 34 CI gate | 254 |

| Sprint | File | Commit |
|--------|------|--------|
| S252: in-toto attestation generator | [docs/sprints/2026-12-13-sprint-252-intoto-attestation-generator.md](docs/sprints/2026-12-13-sprint-252-intoto-attestation-generator.md) | — |
| S253: Sigstore verifier | [docs/sprints/2026-12-13-sprint-253-sigstore-verifier.md](docs/sprints/2026-12-13-sprint-253-sigstore-verifier.md) | — |
| S254: Provenance chain proof + Cycle 34 CI gate | [docs/sprints/2026-12-13-sprint-254-provenance-chain-proof-cycle34-gate.md](docs/sprints/2026-12-13-sprint-254-provenance-chain-proof-cycle34-gate.md) | — |

</details>

<details>
<summary>Cycle 35 — CLI Completion & Dead Code (Sprints 255–259) 🔲 Planned</summary>

**Arc:** Duplicate CLI commands (`Commands::Balance`, `Commands::Withdraw` duplicate `urace token`; `urace work price` duplicates `urace market price`), stub commands that do nothing (`urace trial`, `urace update`, `urace work list`), and unreachable web POST mutations must be resolved. No partial fixes — every stub either ships or is removed.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G201 — Duplicate CLI commands: Commands::Balance, Commands::Withdraw, urace work price | 255 |
| G202 — `urace trial` is a stub; must implement E2E governance harness or remove | 256 |
| G203 — `urace update` is a stub; must implement version check + binary download or remove | 257 |
| G204 — `urace work list` stub; WorkMarket::market_clearing_price() not persistent instance | 258 |
| G205 — Web POST mutations unreachable from operator shell + Cycle 35 CI gate | 259 |

| Sprint | File | Commit |
|--------|------|--------|
| S255: Remove duplicate CLI commands | [docs/sprints/2026-12-13-sprint-255-remove-duplicate-cli-commands.md](docs/sprints/2026-12-13-sprint-255-remove-duplicate-cli-commands.md) | — |
| S256: `urace trial` DoD governance harness | [docs/sprints/2026-12-13-sprint-256-urace-trial-dod-harness.md](docs/sprints/2026-12-13-sprint-256-urace-trial-dod-harness.md) | — |
| S257: `urace update` version check + binary download | [docs/sprints/2026-12-13-sprint-257-urace-update-version-check.md](docs/sprints/2026-12-13-sprint-257-urace-update-version-check.md) | — |
| S258: Market price persistent instance | [docs/sprints/2026-12-13-sprint-258-market-price-persistent-instance.md](docs/sprints/2026-12-13-sprint-258-market-price-persistent-instance.md) | — |
| S259: Web POST mutations + Cycle 35 CI gate | [docs/sprints/2026-12-13-sprint-259-web-post-mutations-cycle35-gate.md](docs/sprints/2026-12-13-sprint-259-web-post-mutations-cycle35-gate.md) | — |

</details>

<details>
<summary>Cycle 36 — Coherence & Config Consolidation (Sprints 260–263) ✅ Complete</summary>

**Arc:** `TunnelManager` is dead code (unreferenced from runtime). `to_chain_units`/`from_chain_units` duplicated between `urace-economics` and `urace-ledger`. Two config stores for the same executor (`RuntimeConfig.executor.openhands_base_url` and `openhands_config.json`). `Goal.created_at` is `String` while all other timestamps are `u64 _secs`. `logging.m2m_diagnostic` and `network.relay_only` are parsed but never used. This cycle removes all incoherence.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G206 — TunnelManager dead code at urace-net/src/tunnel.rs:80–129 | 260 |
| G207 — to_chain_units/from_chain_units duplicated; urace-economics stubs | 261 |
| G208 — Two config stores for openhands_base_url; relay_only/m2m_diagnostic parsed but unused | 262 |
| G209 — Goal.created_at is String; all other timestamps are u64 _secs + Cycle 36 CI gate | 263 |

| Sprint | File | Commit |
|--------|------|--------|
| S260: Remove TunnelManager dead code | [docs/sprints/2026-12-13-sprint-260-remove-tunnel-stub.md](docs/sprints/2026-12-13-sprint-260-remove-tunnel-stub.md) | 7608ddd |
| S261: Consolidate chain-units; remove urace-economics duplicate | [docs/sprints/2026-12-13-sprint-261-consolidate-chain-units.md](docs/sprints/2026-12-13-sprint-261-consolidate-chain-units.md) | 7608ddd |
| S262: Config consolidation; remove unused config fields | [docs/sprints/2026-12-13-sprint-262-config-consolidation.md](docs/sprints/2026-12-13-sprint-262-config-consolidation.md) | 7608ddd |
| S263: Goal timestamp consistency + Cycle 36 CI gate | [docs/sprints/2026-12-13-sprint-263-goal-timestamp-consistency-cycle36-gate.md](docs/sprints/2026-12-13-sprint-263-goal-timestamp-consistency-cycle36-gate.md) | 7608ddd |

</details>

<details>
<summary>Cycle 37 — Temporal Lifecycle Durability (Sprints 264–266) ✅ Complete</summary>

**Arc:** plan.md Tier 2 specifies Temporal as the durable lifecycle persistence backend. The `temporal.rs` adapter in `urace-adapters` exists as a trait stub with no implementation. This cycle implements the Temporal workflow adapter, proves crash recovery with Temporal as backend, and verifies graceful degradation when Temporal is not configured.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G210 — Temporal workflow adapter is a trait stub; no implementation | 264 |
| G211 — Crash recovery not proven with Temporal as backend | 265 |
| G212 — No verification that daemon works correctly when Temporal is disabled | 266 |

| Sprint | File | Commit |
|--------|------|--------|
| S264: Temporal workflow adapter | [docs/sprints/2026-12-13-sprint-264-temporal-workflow-adapter.md](docs/sprints/2026-12-13-sprint-264-temporal-workflow-adapter.md) | 982cb87 |
| S265: Temporal crash recovery proof | [docs/sprints/2026-12-13-sprint-265-temporal-crash-recovery-proof.md](docs/sprints/2026-12-13-sprint-265-temporal-crash-recovery-proof.md) | 982cb87 |
| S266: Temporal config-disabled verification | [docs/sprints/2026-12-13-sprint-266-temporal-config-disabled-verification.md](docs/sprints/2026-12-13-sprint-266-temporal-config-disabled-verification.md) | 982cb87 |

</details>

<details>
<summary>Cycle 38 — Mesh-LLM + LangGraph + Olas (Sprints 267–269) ✅ Complete</summary>

**Arc:** plan.md Tier 3 specifies Mesh-LLM (multi-model inference routing), LangGraph (multi-agent graph orchestration), and Olas (on-chain autonomous service coordination) as optional adapters. All three exist as `default = []` stubs in `urace-adapters`. This cycle delivers all three with feature-flag gating and CI verification.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G213 — Mesh-LLM inference adapter not implemented | 267 |
| G214 — LangGraph multi-agent orchestration adapter not implemented | 268 |
| G215 — Olas on-chain coordination adapter not implemented + Cycle 38 CI gate | 269 |

| Sprint | File | Commit |
|--------|------|--------|
| S267: Mesh-LLM inference adapter | [docs/sprints/2026-12-13-sprint-267-mesh-llm-adapter.md](docs/sprints/2026-12-13-sprint-267-mesh-llm-adapter.md) | 407625f |
| S268: LangGraph multi-agent adapter | [docs/sprints/2026-12-13-sprint-268-langgraph-adapter.md](docs/sprints/2026-12-13-sprint-268-langgraph-adapter.md) | 407625f |
| S269: Olas coordination adapter + Cycle 38 CI gate | [docs/sprints/2026-12-13-sprint-269-olas-adapter-cycle38-gate.md](docs/sprints/2026-12-13-sprint-269-olas-adapter-cycle38-gate.md) | 407625f |

</details>

<details>
<summary>Cycle 39 — SPIFFE/SPIRE + immudb + OpenBao (Sprints 270–272) ✅ Complete</summary>

**Arc:** plan.md Tier 3 specifies SPIFFE/SPIRE (workload identity), immudb (immutable ledger backend), and OpenBao (secrets vault) as optional adapters. All three exist as `default = []` stubs. This cycle delivers all three with feature-flag gating and CI verification.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G216 — SPIFFE/SPIRE workload identity adapter not implemented | 270 |
| G217 — immudb immutable ledger adapter not implemented | 271 |
| G218 — OpenBao secrets vault adapter not implemented + Cycle 39 CI gate | 272 |

| Sprint | File | Commit |
|--------|------|--------|
| S270: SPIFFE/SPIRE workload identity adapter | [docs/sprints/2026-12-13-sprint-270-spiffe-workload-identity.md](docs/sprints/2026-12-13-sprint-270-spiffe-workload-identity.md) | 6511e25 |
| S271: immudb immutable ledger adapter | [docs/sprints/2026-12-13-sprint-271-immudb-ledger-adapter.md](docs/sprints/2026-12-13-sprint-271-immudb-ledger-adapter.md) | 6511e25 |
| S272: OpenBao secrets vault adapter + Cycle 39 CI gate | [docs/sprints/2026-12-13-sprint-272-openbao-secrets-adapter-cycle39-gate.md](docs/sprints/2026-12-13-sprint-272-openbao-secrets-adapter-cycle39-gate.md) | 6511e25 |

</details>

<details>
<summary>Cycle 40 — Production Release Gate (Sprints 273–282) ✅ Complete</summary>

**Arc:** Final cycle before 100% production readiness. Covers module classification audit, documentation sync, proof of all 7 plan.md DoD criteria, stubs removed (`is_paid()`, `TopologyLock`, `ArchitectureCertificate`, `deploy_contract()` real bytecode), compile-time enforcement preventing governance bypass, and a production scenario suite proving URACE in realistic deployment conditions.

**What this closes:**

| Gap | Sprint |
|-----|--------|
| G219 — `urace work list` and `urace crc apply` are stubs | 277 |
| G220 — Exit code 75/76 in `launcher.rs` have no branch logic; settlement stubs exist | 278 |
| G221 — `is_paid()` always returns false; `deploy_contract()` deploys stub bytecode | 279 |
| G222 — Unused config fields remain; `TopologyLock`/`ArchitectureCertificate` are Phase X3 stubs | 280 |
| G223 — Module classification audit (plan.md Phase 1) never formally done | 273 |
| G224 — Documentation sync: CLAUDE.md, plan.md gaps, all new Cycle 26–39 invariants | 274 |
| G225 — plan.md DoD: all 7 criteria not simultaneously verified in a single gate | 275 |
| G226 — Final production release gate with all Cycle 26–40 jobs | 276 |
| G227 — Governance bypass is preventable at compile time; no enforcement exists | 281 |
| G228 — No production scenario suite (multi-node, adversarial, 24h, cold-start, recovery) | 282 |

| Sprint | File | Commit |
|--------|------|--------|
| S273: Module classification audit | [docs/sprints/2026-12-13-sprint-273-module-classification-audit.md](docs/sprints/2026-12-13-sprint-273-module-classification-audit.md) | 9c9fc89 |
| S274: Documentation sync | [docs/sprints/2026-12-13-sprint-274-documentation-sync.md](docs/sprints/2026-12-13-sprint-274-documentation-sync.md) | 9c9fc89 |
| S275: plan.md DoD all 7 criteria proof | [docs/sprints/2026-12-13-sprint-275-plan-dod-all-7-criteria.md](docs/sprints/2026-12-13-sprint-275-plan-dod-all-7-criteria.md) | 9c9fc89 |
| S276: Final production release gate | [docs/sprints/2026-12-13-sprint-276-final-production-release-gate.md](docs/sprints/2026-12-13-sprint-276-final-production-release-gate.md) | 9c9fc89 |
| S277: `urace work list` + `urace crc apply` wired | [docs/sprints/2026-12-13-sprint-277-work-list-crc-apply-wired.md](docs/sprints/2026-12-13-sprint-277-work-list-crc-apply-wired.md) | 9c9fc89 |
| S278: Exit codes + settlement stubs removed | [docs/sprints/2026-12-13-sprint-278-exit-codes-settlement-stubs-removed.md](docs/sprints/2026-12-13-sprint-278-exit-codes-settlement-stubs-removed.md) | 9c9fc89 |
| S279: `is_paid()` + EVM real bytecode | [docs/sprints/2026-12-13-sprint-279-is-paid-evm-real-bytecode.md](docs/sprints/2026-12-13-sprint-279-is-paid-evm-real-bytecode.md) | 9c9fc89 |
| S280: Unused config cleanup + crate removal | [docs/sprints/2026-12-13-sprint-280-unused-config-cleanup-crate-removal.md](docs/sprints/2026-12-13-sprint-280-unused-config-cleanup-crate-removal.md) | 9c9fc89 |
| S281: Governance bypass compile-time enforcement | [docs/sprints/2026-12-13-sprint-281-governance-bypass-compile-enforcement.md](docs/sprints/2026-12-13-sprint-281-governance-bypass-compile-enforcement.md) | 9c9fc89 |
| S282: Production scenario suite | [docs/sprints/2026-12-13-sprint-282-production-scenario-suite.md](docs/sprints/2026-12-13-sprint-282-production-scenario-suite.md) | 9c9fc89 |

</details>
