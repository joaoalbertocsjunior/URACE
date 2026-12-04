# URACE: Architectural Audit, Strategic Verdict & Agent Implementation Specification

**Document Purpose:** Drop-in architectural analysis and executable implementation guide for an autonomous coding agent.

**Source Context:** Comparative implementation-level audit (URACE vs. Autonolas/Olas vs. Lango) and architectural refinement analysis.

**Core Mandate:** *Thin in infrastructure, not thin in governance.* URACE must evolve into a minimal, persistent, implementation-agnostic Product-governance kernel that composes interchangeable open-source execution and infrastructure tools while retaining exclusive authority over Intent, Authority, Lifecycle, Evidence, Acceptance, Reconciliation, and Economic/Trust Governance.

---

## 1. Executive Verdict & Strategic Positioning

### 1.1 Overall Verdict

**Approved with structural conditions.** URACE occupies a uniquely defensible architectural position: governing the continuous evolution of a software product across interchangeable executors, sessions, models, and peers. However, attempting to build an entire standalone infrastructure stack (custom coding agents, inference meshes, workflow engines, P2P transport protocols, and cryptographic primitives) creates unsustainable engineering bloat and delays end-to-end validation.

* **What Olas answers:** *How do we coordinate and economically operate decentralized autonomous services?* (Strongest on-chain registries, staking, and Tendermint consensus).
* **What Lango answers:** *How do we provide a capable, secure, integrated runtime environment for local/networked agents?* (Strongest integrated runtime, observability, and sandboxing—**however, archived on August 22, 2026**, making it unsuitable as a foundational dependency).
* **What URACE answers:** *How do we continuously evolve a Product while preserving its authoritative direction, constraints, evidence, acceptance criteria, and cost-accountable incentives?*

### 1.2 Foundational Architectural Invariants

Any implementation adjustments performed by the AI agent must strictly enforce these invariants:

1. **Governance-First Composition:** URACE owns the *decisions* (why, what, under whose authority, at what cost, with what evidence, and whether accepted); external OSS owns the *mechanics* (how code is edited, how workflows persist, how models infer, how packets route).
2. **Capability Delegation Without Governance Delegation:** External systems may execute tasks, route inference, discover peers, or settle external payments, but they **never** acquire authority to redefine Product Intent, expand their own scope, weaken acceptance criteria, or approve/reward their own work.
3. **Minimum Viable Native Kernel:** URACE must be able to bootstrap and run a complete, cost-bounded evolution cycle using only its native governance kernel, persistent state, and a single executor—without requiring the entire optional ecosystem.
4. **Reuse Before Reinvention & Replaceable Infrastructure:** Prefer mature, interoperable open-source tools behind strict adapter contracts. No external tool may become an unreplaceable architectural lock-in.
5. **Execution Success $\neq$ Product Acceptance:** A passing test suite, a clean Git commit, or a signed attestation from an executor is merely a *claim* or *evidence input*, never automatic proof of valid Product evolution or reward eligibility.

---

## 1a. Current Implementation State (Phase 1 Audit Snapshot — 2026-12-01)

This section records the module classification required by Phase 1 (§5). Do not re-run the read-only audit; begin at Phase 2.

### Crates present in `core/crates/`

| Crate | Classification | Notes |
| :--- | :--- | :--- |
| `urace-authority` | **Core Governance** | `authority.rs`, `policy_store.rs`, `intent_trace.rs`, `fleet_policy.rs`, `cognitive_resume.rs` — §62z gate present and tested |
| `urace-qualification` | **Core Governance** | `qualification.rs`, `delivery_proof.rs`, `outcome_signal.rs`, `trial*.rs`, `quality_floor.rs` — scoring and evidence exist but **no source-type tagging** (G-03 open) |
| `urace-product` | **Core Governance** | `improvement_loop.rs`, `product.rs`, `product_store.rs` — continuous-evolution loop present; **no `AcceptedStateResolver`** (G-01 open) |
| `urace-ledger` | **Core Governance** | Append-only HMAC-chained JSONL ledger; `journal.rs`, `credit_ledger.rs` — closed invariants per CLAUDE.md |
| `urace-settlement` | **Core Governance** | `settlement_manager.rs`, `config_guard.rs` — `SettlementConfigGuard` fingerprint present |
| `urace-governance` | **Core Governance (thin)** | Only `voting_escrow.rs` — Reconciliation Engine absent (G-02 open) |
| `urace-executor` | **Core → needs hardening** | `multi_executor.rs` (Agora plan-selection), `routing.rs`, `capabilities.rs`, `output_validator.rs`, `retry_engine.rs`, `codex_executor.rs` — **no `ExecutorAdapter` typed contract, no `BoundedWorkRequest`** (G-04 open) |
| `urace-p2p` | **Specialized Differentiator** | `kademlia.rs`, `cartel_guard.rs`, `sybil_gate.rs`, `replay_guard.rs`, `peer_task_router.rs` — retain, integrate into Evidence/Trust |
| `urace-p2p-analysis` | **Specialized Differentiator** | Peer analytics; keep native |
| `urace-cost` | **Core Governance** | `cost_tracker.rs`, `cost_model.rs`, `cost_savings.rs` — pricing-table baseline present; pre-execution budget reservation absent (G-05 partial) |
| `urace-economics` | **Core Governance** | UCR economy rules; marketplace settlement behind flag needed (G-05 partial) |
| `urace-identity` / `urace-crypto` | **Core Governance** | Key lifecycle and crypto wallet — retain |
| `urace-artifacts` | **Specialized Differentiator** | Artifact handling; integrate into Evidence admissibility |
| `urace-audit` / `urace-audit-types` | **Core Governance** | Audit trail types — retain |
| `urace-net` / `urace-net-types` | **Generic Infrastructure** | Custom transport — flag for `libp2p` adapter (Tier 3 optional) |
| `urace-benchmarking` | **Core Governance** | Benchmark corpus and runner; keep for regression enforcement |
| `urace-schema` / `urace-primitives` / `urace-types` | **Core Governance** | Shared types; retain |
| `urace-state` | **Core Governance** | `state_reader.rs` with seq-gap tamper detection — retain; extend for `AcceptedStateResolver` |
| `urace-upgrade` | **Core Governance** | Two-phase upgrade / launcher exit-code logic — retain |
| `urace-work` / `urace-work-types` / `urace-project-work` | **Core Governance** | Work market and task types — retain |
| `urace-goals` | **Core Governance** | Goal types — retain |
| `urace-mcp` | **Generic Infrastructure** | MCP server adapter — optional, keep behind feature flag |
| `urace-web` / `urace-tui` | **Generic Infrastructure** | UI surfaces — not on critical path for MVP |
| `urace-exchange` | **Generic Infrastructure** | EVM token contract stub — Tier 3 |

### Confirmed-absent components (must implement in Phase 2–3)

| Component | Gap ID | Status |
| :--- | :--- | :--- |
| `AcceptedStateResolver` | G-01 | **Absent** — `urace-state` can be extended |
| `EvidenceAdmissibility` pipeline with `source_type` tagging | G-03 | **Absent** — `urace-qualification` has delivery proofs but no admissibility classifier |
| 7-stage `ReconciliationEngine` | G-02 | **Absent** — `urace-governance` is a stub |
| `ExecutorAdapter` typed interface + `BoundedWorkRequest` | G-04 | **Absent** — `multi_executor.rs` is plan-selection only, not a bounded work contract |
| OpenTelemetry spans/metrics | Phase 4 | **Absent** — references exist in `bootstrap.rs` and `lib.rs` but no instrumentation emitted |
| OpenHands adapter | Phase 4 | **Absent** |
| Pre-execution budget reservation | G-05 | **Partial** — cost tracking exists; reservation + reconciliation loop missing |
| `ENABLE_P2P_MARKETPLACE` feature flag (default off) | G-05 | **Absent** — marketplace activation needs explicit gate |

### §1b Non-Kernel Component Classification (Audit Snapshot — 2026-12-04)

This section extends the Phase 1 audit to Specialized Differentiator and Generic Infrastructure crates, applying the same rigour as §1a: state table, confirmed-absent components, and gap IDs (G-07 through G-11, detailed in §4).

#### Crates present in `core/crates/` — non-kernel tier

| Crate | Classification | Notes |
| :--- | :--- | :--- |
| `urace-p2p` | **Specialized Differentiator** | 34 source files; closed security invariants per CLAUDE.md (cartel timing evasion, settlement rail substitution); `SlashSink` trait present — covers slashing only; **no `PeerAdmissionContract` typed interface** (G-07 open); **depends on `urace-executor`** — layering inversion: shared types must move to `urace-types` (G-07 open) |
| `urace-p2p-analysis` | **Specialized Differentiator** | Peer analytics (`graph_monitor.rs`, `reputation_diversity.rs`, `network_health.rs`); depends directly on `urace-p2p` without abstraction layer; **no OpenTelemetry emission** — Phase 4 instrumentation covers this; no traits defined |
| `urace-artifacts` | **Specialized Differentiator** | `provenance.rs` present but **no `ProvenanceTier` enum, no `source_type` field** — peer-sourced artifacts are indistinguishable from local artifacts at the admissibility layer (G-08 open); no traits defined |
| `urace-executor` | **Core — needs hardening** | `SandboxBackend`, `GrantValidator`, `FitScorer` traits present; **no `ExecutorAdapter` typed contract, no `BoundedWorkRequest`** (G-04 open — see §4); `codex_executor.rs` untyped against any adapter; none of the G-04 prescribed crates (`globset`, `secrecy`, `subtle`, `uuid`) appear in `Cargo.toml` |
| `urace-net` | **Generic Infrastructure** | STUN, NAT traversal, DDNS, tunnel utilities; **no `TransportAdapter` trait** (G-09 open); becomes the first concrete implementation once the trait is defined in `urace-net-types` |
| `urace-net-types` | **Generic Infrastructure** | Gossip message types only; correct home for the `TransportAdapter` trait definition (G-09 open); currently absent |
| `urace-mcp` | **Generic Infrastructure** | MCP server adapter; depends on `urace-authority` but **`tools.rs` has no per-tool §62z gate audit** — qualifying-action bypass via MCP protocol possible (G-11 open); **not behind `#[cfg(feature = "mcp")]` with no-op stub** (G-11 open) |
| `urace-exchange` | **Generic Infrastructure — reclassify** | §1a labels this "EVM token contract stub" but it contains live feature marketplace logic: `equity_auto_trade.rs`, `feature_catalog.rs`, `feature_policy.rs`, `runtime_features.rs`; `SemanticBackend` trait present; **`equity_auto_trade.rs` activates without `ENABLE_P2P_MARKETPLACE=false` gate** — extends G-05 scope to this crate; `urace-authority` dep confirms qualifying actions may flow through here |
| `urace-web` | **Generic Infrastructure** | 25 source files; web UI + API routes; `auth.rs` for session authentication — not a qualifying-action path; not on critical path for MVP |
| `urace-tui` | **Generic Infrastructure** | `ratatui`-based terminal UI; no governance coupling; not on critical path for MVP |

#### Confirmed-absent components (non-kernel — must address in Phase 2 or Phase 4–5)

| Component | Gap ID | Status |
| :--- | :--- | :--- |
| `PeerAdmissionContract` typed trait in `urace-p2p` | G-07 | **Absent** — admission policy is untyped across `sybil_gate.rs`, `cartel_guard.rs`, `replay_guard.rs` |
| `urace-p2p → urace-executor` dependency removed | G-07 | **Present (wrong direction)** — shared types that both crates need must move to `urace-types` |
| `ProvenanceTier` enum on artifact types in `urace-artifacts` | G-08 | **Absent** — `provenance.rs` exists but carries no tier classification; peer-sourced artifacts enter pipeline untagged |
| Artifact admissibility gate (peer-attested requires second attestation) | G-08 | **Absent** — depends on G-03 source_type tagging completing first |
| `TransportAdapter` trait in `urace-net-types` | G-09 | **Absent** — `urace-p2p/transport.rs` is a concrete implementation; no trait defined anywhere in the net stack |
| `submitter_peer_id` and `submitter_reputation_snapshot` on `EvidenceRecord` | G-10 | **Absent** — `peer_task_router.rs` routes tasks to peers but evidence enters `urace-qualification` without peer attribution |
| `is_qualifying_mcp_tool()` classifier and §62z gate per tool in `urace-mcp/tools.rs` | G-11 | **Absent** — `urace-authority` is a dep but no per-tool gate audit has been performed |
| `#[cfg(feature = "mcp")]` with no-op stub in `urace-mcp` | G-11 | **Absent** — crate activates unconditionally in all builds |
| `ENABLE_P2P_MARKETPLACE=false` gate on `urace-exchange` | G-05 | **Absent** — `equity_auto_trade.rs` activates without the flag; extends the G-05 scope already tracked in §4 |

---

## 2. Assessment Rationale: What Was Evaluated, Considered & Decided

| Domain / System | Why It Was Assessed | Key Considerations & Trade-offs | Verdict |
| :--- | :--- | :--- | :--- |
| **URACE Core** | Evaluate existing implementation maturity vs. architectural claims (`joaoalbertocsjunior/URACE`). | Strong lifecycle, quarantine, cartel/Sybil detection, and ledger concepts, but README notes *"Not Ready for General Use."* Biggest risk is failing to prove end-to-end reliability across restarts and adversarial inputs. | **Retain & Harden** as a focused 6-component governance kernel + native economic/trust rules. |
| **OpenHands** | Evaluate as primary software engineering executor (`Software Agent SDK`). | Directly handles repo manipulation, terminal execution, file edits, and testing behind a clean REST/WebSocket boundary. Eliminates need for custom coding agents. | **Adopt as Default** software executor (Tier 1). |
| **OpenTelemetry** | Evaluate to standardize traces, metrics, and logs across external executors. | Eliminates custom observability stacks; enables end-to-end correlation via URACE IDs (`Lifecycle`, `Intent`, `Operation`, `Executor`, `Evidence`). | **Adopt Immediately** as standard observability (Tier 1). |
| **Temporal** | Evaluate for crash recovery and persistent long-running lifecycle execution. | Solves worker crashes, retries, and timers natively. Must act strictly as durable execution mechanics, never as lifecycle authority. | **Tier 2 Priority:** Evaluate early for lifecycle durability. |
| **Cedar / OPA** | Evaluate to replace custom policy/authorization evaluation logic. | Cedar fits Principal-Action-Resource-Context; OPA fits general policy-as-code. Avoid running both simultaneously without clear separation. | **Tier 2 Priority:** Map existing semantics; adopt one adapter. |
| **in-toto / Sigstore** | Evaluate for verifiable execution provenance and artifact signing. | Proves *who* ran *what* process and artifact integrity for local/P2P artifacts, though does not prove alignment with Product Intent. | **Tier 2 Priority:** Adopt for evidence provenance and artifact signing. |
| **SPIFFE / SPIRE** | Evaluate for workload and multi-executor identity credentials. | Eliminates custom identity plumbing via short-lived verifiable credentials; URACE retains delegation and trust authority. | **Tier 2/3 Conditional:** Introduce when multi-executor/peer identity warrants it. |
| **libp2p** | Evaluate to replace custom P2P networking and transport code. | Mature peer discovery, addressing, and encrypted transport, but peer discovery does not establish trust or admission. | **Tier 3 Optional Adapter:** Delegate P2P transport; keep peer trust/Sybil/admission native. |
| **UCR & Native Economy** | Evaluate whether to keep or drop URACE's native credit/reward/cost model. | Separating economic balance from reputation/trust and gating rewards on quality passes is a core differentiator, though multi-party marketplace settlement is premature for MVP. | **Keep UCR & Economic Rules Native** (always enforce budgets/costs; activate marketplace settlement progressively). |
| **Olas (Autonolas)** | Evaluate for decentralized execution, consensus, and on-chain economy. | Unmatched on-chain registries, staking, and multisig service coordination, but introduces heavy deployment complexity and framework coupling. | **Tier 3 Optional Adapter:** Use when external decentralized services or on-chain settlement are needed. |
| **LangGraph & Mesh-LLM** | Evaluate for multi-step agent graphs and distributed model inference. | LangGraph excels at inner-task workflows; Mesh-LLM pools inference via OpenAI-compatible API (public meshes carry confidentiality risks). | **Tier 3 Optional Adapters:** Inner-task workflows & private-default inference backend. |
| **immudb & OpenBao** | Evaluate for tamper-evident audit storage and dedicated secrets management. | Valuable at enterprise/network scale, but heavy operational overhead for minimal deployments. | **Tier 3 Conditional:** Start with append-only signed ledger; adopt if scale requires. |
| **Lango** | Evaluate as a full-featured integrated agent runtime (`langoai/lango`). | Impressive observability (`RunLedger`), security (KMS, sandboxing), and interoperability (MCP/A2A), **but repository was archived (read-only) on Aug 22, 2026**. | **Reject as Dependency.** Study and borrow patterns only. |
| **AGNTCY** (AAIF #57) | Evaluate for overlap with URACE's identity, observability, P2P, and sandboxing layers. | Infrastructure layer (discovery, identity, transport, observability) — orthogonal to URACE's governance mandate. `Observe/MCE` computes output-quality metrics (factual accuracy, coherence) on top of OpenTelemetry; `SHADI` is a sandboxed executor host with identity-gated secret release. Neither touches G-01 through G-06. No intent overlap: AGNTCY answers how agents discover/trust/communicate; URACE answers what gets decided, by whom, with what evidence, and whether accepted. | **No embrace now.** File `Observe/MCE` as a future Phase 4 signal source for Evidence Admissibility (G-03); `SHADI` as a potential Tier 3 executor host alternative. Nothing to act on before Phase 2 is complete. |
| **Agentic Resource Registry / Observal** (AAIF #59) | Evaluate for overlap with URACE's executor registry and evidence/observability pipeline. | No governance overlap. In a combined deployment Observal governs, versions, and installs approved skills, MCP servers, and harness configs onto the machine where URACE's executor runs, then collects post-session traces via client hooks. Those traces flow into URACE's Evidence Admissibility pipeline as `executor_claim` signals — the weakest admissibility tier — so URACE still requires `deterministic_test` or `independent_validator` evidence before acceptance. No governance authority transfers to Observal. | **Complementary environment layer** (operator-side, not a URACE dependency). Not required for any phase; relevant only when an operator wants versioned skill/MCP governance beneath the executor. |

---

## 3. Target Architecture: Native Kernel vs. External Stack

### 3.1 The Six Native URACE Kernel Components

The AI agent must consolidate native URACE logic around these six non-negotiable subsystems, supported by cross-cutting **Native Economic & Trust Governance**:

1. **Intent Resolver:** Maintains authoritative Product purpose, constraints, priorities, and evolution boundaries. Executors can propose Intent updates, never authorize them.
2. **Authority & Delegation Engine:** Enforces default-deny policies, least-privilege scoping, delegation expiration, and human supremacy. Prevents self-escalation during self-evolution.
3. **Lifecycle Engine:** Controls continuous evolution (Plan $\rightarrow$ Select $\rightarrow$ Delegate $\rightarrow$ Evaluate $\rightarrow$ Accept/Reject $\rightarrow$ Checkpoint $\rightarrow$ Continue) independently of executor sessions.
4. **Evidence Admissibility Engine:** Distinguishes *evidence existence* from *evidence sufficiency*. Evaluates provenance, detects contradictions/fabrications, and rejects self-certified claims.
5. **Quality & Acceptance Engine:** Evaluates quality deltas, detects regressions, enforces acceptance thresholds, triggers rollbacks, and updates the canonical **Accepted Product State**.
6. **Cross-Executor Reconciliation Engine:** Resolves multi-executor and multi-peer outputs across 7 dimensions: Baseline, Authority, Artifact, Evidence, Intent, Resource, and Acceptance.

### 3.2 Ownership Splits: P2P, Costs, and UCR Economy

To prevent infrastructure bloat while preserving URACE's strategic value, enforce these exact ownership boundaries:

#### A. P2P Ownership Split (Transport vs. Trust)
* **External Adapter (`libp2p` — Optional):** Owns peer discovery, addressing (`multiaddr`), encrypted stream transport, and message routing.
* **URACE Native Trust & Governance:** Owns peer admission policy, identity/delegation verification (optionally backed by `SPIFFE/SPIRE`), quarantine before execution of borrowed features, artifact sanitization, and Sybil/cartel detection. *Discovering a peer never grants trust or acceptance rights.*

#### B. Cost & Gain Ownership Split (Metering vs. Governance)
* **External Systems (OpenHands, Mesh-LLM, Olas, Cloud Providers):** Report raw telemetry and metering (tokens consumed, compute duration, API fees, retry counts). They cannot authorize budgets or self-certify value.
* **URACE Native Economic Governance:**
  * **Cost Control (Always Active):** Enforces pre-execution budgets, spending caps, task tiering/model routing rules, and hard budget-exhaustion pauses. Reconciles reported external metering against authorized limits.
  * **Gain Optimization (Quality-Gated):** Ties UCR reward issuance strictly to verified quality-gate passes and canonical Product improvements—never raw task completion. Maintains strict separation between economic balance (UCR) and consensus/reputation weight so participants cannot buy authority.

#### C. Progressive UCR Activation
* **Tier 1 / Single-Node Mode:** Active budget caps, cost metering reconciliation, and internal UCR accounting/attribution ledger.
* **Tier 2/3 / Multi-Peer & Marketplace Mode:** Progressive activation of feature borrowing pricing, cross-peer settlement, anti-collusion enforcement, and optional external payment/staking bridges (e.g., `Olas` or escrow adapters).

### 3.3 Architecture Flow & Boundary

```
[ PRODUCT / REALITY / HUMAN INTENT ]
                 │
                 ▼
┌─────────────────────────────────────────────────────────┐
│                URACE GOVERNANCE KERNEL                  │
│  Intent │ Authority │ Lifecycle │ Evidence │ Acceptance │
│  Reconciliation │ Native Cost, UCR & Trust Governance   │
└───────────────────────────┬─────────────────────────────┘
                            │ Bounded Work Request
                            │ (Scoped Auth, Budget Cap, Baseline Ref)
                            ▼
┌─────────────────────────────────────────────────────────┐
│         UNIVERSAL EXECUTOR & CAPABILITY CONTRACTS       │
└───┬───────────────────┬───────────────────┬─────────────┘
    │                   │                   │
    ▼                   ▼                   ▼
[OpenHands]        [LangGraph]       [Olas / libp2p]
(Default Code)  (Complex Graphs)  (Optional P2P/Services)
    │                   │                   │
    └───────────────────┼───────────────────┘
                        │ Optional Inference (Private Mesh Default)
                        ▼
                   [Mesh-LLM]
                        │
                        ▼
    (Execution Artifacts, Metered Usage, Provenance)
                        │
                        ▼
┌─────────────────────────────────────────────────────────┐
│           URACE VERIFICATION & ACCEPTANCE               │
│  1. Admissibility Check (in-toto / Sigstore / Tests)    │
│  2. 7-Point Reconciliation & Quality Gate               │
│  3. Accepted Product State Update & Checkpoint          │
│  4. Cost Reconciliation, UCR Settlement & Continuation  │
└─────────────────────────────────────────────────────────┘
```

### 3.4 Tiered Stack Classification

* **Tier 1 (Core Foundation — Required for MVP):** URACE Governance Kernel (6 subsystems + native budget/cost/UCR ledger), Universal Executor Contract, Durable State Storage, OpenHands (default software executor), OpenTelemetry (observability), Minimal Native Fallback Executor (bootstrap/diagnostics).
* **Tier 2 (High-Value Hardening — Adopt Post-Audit):** Temporal (lifecycle durability), Cedar or OPA (policy evaluation), in-toto + Sigstore (provenance & artifact signing), SPIFFE/SPIRE (workload/peer identity).
* **Tier 3 (Specialized / Optional Adapters):** libp2p (P2P transport), Olas (decentralized service coordination/settlement), LangGraph (inner-task workflow graphs), Mesh-LLM (distributed inference), NATS (messaging), immudb (tamper-evident audit storage), OpenBao (secrets management), Prometheus/Grafana.

---

## 4. Identified Implementation Gaps & Risks (Must Address)

The audit identified **eleven implementation gaps** in the current repository (G-01 through G-11) that prevent production readiness. G-01 through G-06 were identified in the original kernel audit; G-07 through G-11 were added by the §1b non-kernel audit:

| ID | Risk / Gap | Severity | Failure Consequence | Required Engineering Treatment |
| :--- | :--- | :--- | :--- | :--- |
| **G-01** | **Ambiguous Accepted-State Resolution** | **Critical** | Repository `HEAD` or an executor's local commit gets conflated with the authoritative Product state; executors work on stale baselines. | Implement a deterministic `AcceptedStateResolver` that tracks canonical baselines, applied Intent revisions, and pending vs. accepted diffs separately from raw Git `HEAD`. **Confirmed absent** — extend `urace-state`. |
| **G-02** | **Conceptual Reconciliation Logic** | **Critical** | Two individually valid executor outputs merge into a broken product state, or conflicting evidence is silently ignored. | Implement explicit 7-stage reconciliation: (1) Baseline, (2) Authority, (3) Artifact, (4) Evidence, (5) Intent, (6) Resource, (7) Acceptance. **Confirmed absent** — `urace-governance` is a stub with only `voting_escrow.rs`. |
| **G-03** | **Missing Evidence Admissibility Rules** | **Critical** | Executor self-reports, LLM confidence scores, or valid signatures on bad code are treated as proof of Product improvement. | Implement an admissibility classifier separating *Claims* (executor logs), *Process Proofs* (in-toto/tests), and *Authoritative Decisions* (independent validation/human approval). **Confirmed absent** — `urace-qualification` has `delivery_proof.rs` and `outcome_signal.rs` but no `source_type` tagging or admissibility classifier. |
| **G-04** | **Boundary Authority Leakage** | **Critical** | Scope restrictions in a work request are advisory only; an executor modifies out-of-scope files, leaks secrets, or escalates privileges. | Bind work requests to scoped credentials, restricted workspaces, strict tool allowlists, hard timeouts, and idempotent cancellation/retry tokens. **Confirmed absent** — `urace-executor/multi_executor.rs` is a plan-selection helper, not a bounded work contract; no `BoundedWorkRequest` or `ExecutorAdapter` typed interface exists. Prescribed crates: `globset` (BurntSushi) for `allowed_paths[]` / `forbidden_paths[]` — compiles multiple glob patterns into a single DFA, correct edge-case semantics, stable API; `secrecy` (Tony Arcieri / RustCrypto) for `authority_token` — wraps sensitive values so they cannot be accidentally exposed via `Debug`/`Display` or logged in traces; `subtle` (Dalek Cryptography) for `authority_token` equality checks — constant-time comparison via `subtle::ConstantTimeEq` prevents timing attacks on secret comparison; must be an explicit direct dependency in `urace-executor`, not relied upon transitively via `ed25519-dalek` (which uses `subtle` internally for signature math — a different call site, different purpose); `uuid` v7 for `request_id` idempotency keys — time-ordered, globally unique, collision-free. Rolling custom implementations for any of these on a security-critical boundary is the wrong trade-off. |
| **G-05** | **Unbounded Resource Consumption & Unvalidated Economy** | **High** | Autonomous continuation loops exhaust API/compute budgets, or rewards/UCR are issued for fabricated evidence, circular approvals, or unverified execution. | Enforce hard pre-execution budget caps, reconcile reported telemetry against native cost limits, gate UCR rewards strictly on quality-gate passes, and decouple UCR balance from trust weight. **Partial** — `urace-cost` tracks costs against a pricing table; pre-execution reservation loop and `ENABLE_P2P_MARKETPLACE=false` gate are absent. The same flag must gate `urace-exchange`: §1b reclassifies it as containing live marketplace activation logic (`equity_auto_trade.rs`, `runtime_features.rs`) — not an inert EVM stub. Prescribed crate: `rust_decimal` (Paul Mason) for `max_cost_usd` budget arithmetic — floating-point arithmetic for budget caps is a correctness bug that becomes a budget-bypass vulnerability; exact decimal arithmetic is non-negotiable on a financial enforcement boundary. |
| **G-06** | **Implicit Failure Semantics** | **High** | Process crashes, provider outages, or partial outputs corrupt lifecycle state or cause infinite retry loops. | Implement explicit state-machine transitions for all 10 failure modes (see Section 5.3). `urace-executor/retry_engine.rs` exists but lifecycle-level failure state machine is unverified. Prescribed crate: `thiserror` (David Tolnay) for typed failure mode error variants — `anyhow` is present for binary error propagation, but `thiserror` is correct at crate library boundaries where callers must match on failure variants; rolling manual error boilerplate across 10 failure modes diverges from the type system over time. |
| **G-07** | **Absent `PeerAdmissionContract` Interface & Layering Inversion** | **High** | (1) The `libp2p` transport swap (Phase 5) requires touching `sybil_gate.rs` and `cartel_guard.rs` internals, violating §7.8 replaceability. (2) `urace-p2p` depends on `urace-executor` — an accidental capability escalation: P2P routing paths can invoke executor logic directly, blurring the §3.2A boundary (transport mechanics vs. trust/admission). | Define `PeerAdmissionContract` trait in `urace-p2p`: `evaluate(peer_id, collateral, reputation) -> AdmissionDecision`, `quarantine(peer_id) -> QuarantineToken`, `revoke(token) -> ()`. Wire `sybil_gate.rs` and `cartel_guard.rs` as implementations behind this trait. Break `urace-p2p → urace-executor` dependency: identify the shared types each crate actually needs from the other; move them to `urace-types`; both crates depend downward on `urace-types` only. **Phase 3** for the dependency inversion (prerequisite — see Phase 3 step 3). **Phase 5** for `PeerAdmissionContract` trait definition and `sybil_gate.rs`/`cartel_guard.rs` wiring. |
| **G-08** | **Absent Artifact Provenance Tier & Admissibility Gate** | **High** | A peer-submitted artifact (syntactically valid, Sigstore-signed, but malicious) enters the acceptance pipeline without provenance-tier classification. The Evidence Admissibility Engine has no artifact-level field to gate on — the circular attestation path documented in G-10 extends directly into artifact acceptance. | Add `ProvenanceTier` enum to `urace-artifacts`: `LocalUnsigned`, `ExecutorSigned`, `PeerAttested`, `CryptographicAttestation`. Enforce: `PeerAttested` artifacts require a second `CryptographicAttestation` from a non-submitting peer before admissibility. `in-toto` link verification at artifact intake is the Phase 5 implementation path; the enum and the gate must land in **Phase 4**. **Depends on G-03 source_type tagging completing first.** |
| **G-09** | **Absent `TransportAdapter` Contract** | **Medium** | Migrating `urace-p2p` from its native `transport.rs` to `libp2p` (Phase 5, Tier 3) requires touching P2P trust/admission logic. The §3.2A ownership split (libp2p owns transport mechanics, URACE native owns trust/admission) is architecturally unenforceable without an adapter boundary between the two layers. | Define `TransportAdapter` trait in `urace-net-types`: `connect(peer_addr: &str) -> Result<TransportHandle, NetError>`, `send(handle: &TransportHandle, bytes: &[u8]) -> Result<(), NetError>`, `recv(handle: &TransportHandle) -> Result<Bytes, NetError>`, `disconnect(handle: TransportHandle)`. Refactor `urace-p2p/transport.rs` as the first concrete implementation behind this trait. `urace-p2p` depends on the trait via `urace-net-types` only, not on the implementation crate. **Phase 5.** |
| **G-10** | **Absent Peer-Sourced Evidence Attribution** | **High** | A coalition of colluding peers cross-validates each other's fabricated evidence; each submission appears as independent validation because `EvidenceRecord` carries no `peer_id`. The circular attestation attack is structurally enabled — `EvidenceAdmissibility` cannot detect it without submission-origin tracking. | Add `submitter_peer_id: Option<PeerId>` and `submitter_reputation_snapshot: Option<u64>` to `EvidenceRecord` in `urace-qualification`. `PeerTaskRouter` must set both fields before dispatching evidence to `urace-qualification`. **Phase 2** delivers the attribution fields (integrates with the G-03 admissibility classifier — same PR). **Phase 5** adds the graph-edge anti-collusion rule: `EvidenceAdmissibility` rejects `independent_validator` claims where submitter and validator share a known reputation graph edge. Depends on G-07 `PeerAdmissionContract` for the edge query. |
| **G-11** | **Unaudited §62z Gate on MCP Tool Surface** | **High** | An MCP client can invoke tools in `urace-mcp/tools.rs` that constitute qualifying actions (goal creation, state mutation, spending) without passing the §62z authority gate. This is a named hard-invariant bypass path through the MCP protocol surface; the crate holds `urace-authority` as a dependency but that import does not prove each tool calls the gate. | Audit each tool in `tools.rs` against `scope_required_authorities()` and `classify_operation()`. Add `is_qualifying_mcp_tool(tool_name: &str) -> bool` classifier; wrap every qualifying tool with an `urace-authority::authority` gate call before execution. Gate the entire crate behind `#[cfg(feature = "mcp")]` with a no-op stub so it is structurally disabled in minimal builds. **Phase 2** — this is a §62z invariant and cannot be deferred to Phase 4. |

---

## 5. Phased Agent Work Order

Execute the following phases **sequentially**. Do not skip the audit phase or begin writing external adapters before the native governance contracts are verified.

### Phase 1: Repository Audit & Component Classification ✓ COMPLETE — see §1a

The module mapping table in §1a satisfies all three steps of this phase. **Begin at Phase 2.**

### Phase 2: Harden Core Kernel & Economic Contracts (Addresses G-01 through G-05, G-10 attribution fields, G-11)

1. **Implement `AcceptedStateResolver`:**
   * Define canonical state schema containing: `product_state_id`, `baseline_commit_hash`, `active_intent_revision`, `accepted_contributions[]`, and `pending_candidates[]`.
   * Ensure repository `HEAD` can never advance the canonical state without passing the Quality & Acceptance Gate.
2. **Implement `EvidenceAdmissibility` Pipeline:**
   * Tag all incoming evidence with `source_type` (`executor_claim`, `deterministic_test`, `independent_validator`, `cryptographic_attestation`, `human_approval`).
   * Enforce rule: *No contribution can pass acceptance or earn UCR rewards solely on `executor_claim` evidence.*
3. **Implement 7-Stage `ReconciliationEngine`:**
   * Validate incoming results sequentially across: Baseline match $\rightarrow$ Authority grant validity $\rightarrow$ Artifact merge/compatibility $\rightarrow$ Evidence admissibility $\rightarrow$ Intent alignment $\rightarrow$ Resource budget compliance $\rightarrow$ Combined quality delta.
4. **Harden Native Cost & UCR Economic Governance:**
   * Implement pre-execution budget reservation (`max_tokens`, `max_cost_usd`, `max_wall_seconds`) and post-execution telemetry reconciliation.
   * Gate UCR reward minting/transfer strictly on passing Acceptance; keep UCR balances decoupled from governance/consensus trust weights.
   * Keep multi-peer marketplace pricing/settlement behind a feature flag (`ENABLE_P2P_MARKETPLACE=false` by default) until single-node accounting invariants pass tests.
5. **Enforce Self-Evolution Guardrails:**
   * Hardcode protected governance paths (Intent definitions, Authority rules, Acceptance thresholds, Budget caps, Kernel invariants) as read-only for autonomous executors unless an explicit, signed human override token is present.
6. **Add Peer Attribution Fields to `EvidenceRecord` (G-10, Phase 2 slice):**
   * Add `submitter_peer_id: Option<PeerId>` and `submitter_reputation_snapshot: Option<u64>` to `EvidenceRecord` in `urace-qualification`. Deliver in the same PR as step 2 (`EvidenceAdmissibility` pipeline) — the admissibility classifier must be able to read these fields on day one.
7. **Audit and Gate `urace-mcp` Tool Surface (G-11):**
   * Audit every tool in `urace-mcp/tools.rs` against `scope_required_authorities()` and `classify_operation()`. Add `is_qualifying_mcp_tool(tool_name: &str) -> bool` classifier. Wrap every qualifying tool with an `urace-authority::authority` gate call before execution. Gate the entire crate behind `#[cfg(feature = "mcp")]` with a no-op stub. This is a §62z hard-invariant item — it cannot be deferred to Phase 4.

### Phase 3: Formalize Universal Executor Contract & Failure Semantics (Addresses G-04, G-06, G-07 dep inversion)

1. Define a strict, language-typed `ExecutorAdapter` interface:
   * `capabilities() -> list[Capability]`
   * `submit(work_request: BoundedWorkRequest) -> ExecutionHandle`
   * `status(handle: ExecutionHandle) -> ExecutionStatus`
   * `collect(handle: ExecutionHandle) -> ExecutionResult` (returns artifacts, raw logs, metered resource usage, and provenance metadata)
   * `cancel(handle: ExecutionHandle) -> CancellationReceipt`
2. Ensure `BoundedWorkRequest` includes: `request_id` (idempotency key), `intent_ref`, `authority_token`, `allowed_paths[]`, `forbidden_paths[]`, `max_budget`, `timeout_seconds`, and `baseline_state_id`.
3. **Resolve `urace-p2p → urace-executor` layering inversion (G-07 prerequisite):** Identify the types that cross this boundary; move them to `urace-types`. Both crates depend downward on `urace-types` only. This must land before Phase 5 adapter scaffolding — it is a hard prerequisite for the `PeerAdmissionContract` trait (G-07) and the `TransportAdapter` trait (G-09) to compile cleanly.
4. Implement deterministic failure handling in the Lifecycle Engine:
   * *Provider/Network Outage* $\rightarrow$ Exponential backoff retry within `max_budget`.
   * *Executor Crash* $\rightarrow$ Checkpoint recovery and task reassignment.
   * *Invalid Output / Failed Gate* $\rightarrow$ Reject candidate, record negative evidence, withhold UCR reward, re-plan if budget permits.
   * *Insufficient Evidence* $\rightarrow$ Set state to `DEFERRED_PENDING_VERIFICATION`; trigger independent validation task.
   * *Policy/Scope Violation* $\rightarrow$ Immediate `BLOCK` + quarantine artifact + revoke delegation token.
   * *Budget Exhausted / Explicit User Pause* $\rightarrow$ Clean checkpoint and transition to `PAUSED_AWAITING_AUTHORIZATION`.

### Phase 4: Implement Tier 1 Integrations (Addresses G-08 enum+gate)

1. **OpenHands Adapter:** Build the default software-engineering adapter implementing `ExecutorAdapter` via OpenHands' Agent Server / Software Agent SDK. Bind workspace root strictly to an isolated branch/sandbox matching `baseline_state_id` and capture metered resource telemetry.
2. **Native Bootstrap Fallback:** Retain a lightweight deterministic native executor for environment diagnostics, health checks, and offline bootstrapping.
3. **OpenTelemetry Instrumentation:** Emit standardized spans and metrics across all lifecycle transitions and cost events, tagged with `urace.lifecycle_id`, `urace.intent_id`, `urace.operation_id`, `urace.executor_id`, and `urace.state_id`.
4. **Artifact Provenance Tier — enum + admissibility gate (G-08, Phase 4 slice):** Add `ProvenanceTier` enum (`LocalUnsigned`, `ExecutorSigned`, `PeerAttested`, `CryptographicAttestation`) to `urace-artifacts`; enforce that `PeerAttested` artifacts require a second `CryptographicAttestation` from a non-submitting peer before admissibility passes. This is pure Rust — no external tooling required. G-03 source_type tagging (Phase 2) must already be merged. The `in-toto` link verification wiring is Phase 5.

### Phase 5: Progressive Tier 2 & Tier 3 Adapter Scaffolding (Addresses G-07 trait wiring, G-08, G-09)

1. **Close internal structural gaps before external adapters (G-07, G-08, G-09):**
   * **G-07 — `PeerAdmissionContract` trait:** Define the trait in `urace-p2p` (`evaluate`, `quarantine`, `revoke`); wire `sybil_gate.rs` and `cartel_guard.rs` as implementations. The dep inversion prerequisite (Phase 3 step 3) must already be merged.
   * **G-08 — `in-toto` link verification at artifact intake:** The `ProvenanceTier` enum and admissibility gate land in Phase 4 step 4. This Phase 5 slice wires `in-toto` attestation verification at the point artifacts are admitted — mandatory when P2P or external artifacts are enabled. `ProvenanceTier` (Phase 4) must already be merged.
   * **G-09 — `TransportAdapter` trait:** Define the trait in `urace-net-types` (`connect`, `send`, `recv`, `disconnect`); refactor `urace-p2p/transport.rs` as the first concrete implementation; `urace-p2p` depends on the trait via `urace-net-types` only.
2. Create pluggable, **optional** external adapter interfaces (disabled by default in minimal config) for:
   * **Durability:** `Temporal` workflow wrapper for outer lifecycle persistence.
   * **Policy:** `Cedar` or `OPA` external policy decision point (PDP) adapter.
   * **Provenance & Signing:** `in-toto` attestation generator and `Sigstore` artifact verifier (mandatory when P2P/external artifacts are enabled).
   * **P2P & Identity:** `libp2p` transport/discovery adapter + `SPIFFE/SPIRE` workload identity adapter, wired into URACE's native quarantine, peer admission, and Sybil/cartel filter.
   * **Extended Executors, Inference & Settlement:** `LangGraph` (multi-step internal sub-workflows), `Mesh-LLM` (OpenAI-compatible endpoint adapter defaulting to private mesh), and `Olas` (decentralized service & external settlement adapter).
3. Verify that URACE boots, passes all governance and budget tests, and completes a full evolution cycle with **all Tier 2 and Tier 3 adapters disabled**.

---

## 5a. Dependency Selection Rule & License Audit (URACE is Apache-2.0)

**Dependency Selection Rule:** Reach for a proven crate at every cross-cutting correctness or security boundary; write native Rust only for URACE's governance logic that no crate can know. A boundary qualifies when: (1) wrong custom code equals a vulnerability or correctness bug, (2) the problem has real edge cases custom code handles poorly, (3) a trusted author with a stable API already solved it, and (4) the dependency reduces long-term maintenance burden versus a custom implementation. Ergonomics, convenience, and domain logic that is unique to URACE's governance model do not qualify — those stay native.

**License Evaluation Rule:** Before adding any dependency, answer two questions in order:

1. **How tightly is this coupled to the governance kernel?**
   - Statically linked into kernel crates → must be MIT, Apache-2.0, or BSD-3-Clause
   - Adapter boundary (severable) → LGPL acceptable
   - Read-only integration, never patched → MPL-2.0 acceptable
   - GPL, AGPL, SSPL → reject regardless of coupling

2. **Can it be replaced without rewriting governance logic?**
   - No → the license terms bind URACE's Apache-2.0 distribution permanently — treat as an architectural constraint, not a dependency choice; reject anything beyond BSD-3-Clause
   - Yes → risk is bounded; add it, document coupling level and replaceability in this table

The specific license thresholds are the output of these two answers, not the rule itself. When in doubt: if removing the dependency would require touching `urace-authority`, `urace-ledger`, `urace-qualification`, `urace-settlement`, or `urace-p2p`, the coupling is kernel-level and only MIT/Apache-2.0/BSD-3-Clause applies.

All tools and libraries referenced in this plan were audited against Apache-2.0 compatibility. Two require ongoing constraints; all others are clear.

| Dependency | License | Status | Constraint |
| :--- | :--- | :--- | :--- |
| OpenHands | MIT | Clear | — |
| OpenTelemetry | Apache-2.0 | Clear | — |
| Temporal | MIT | Clear | — |
| Cedar | Apache-2.0 | Clear | — |
| OPA | Apache-2.0 | Clear | — |
| in-toto | Apache-2.0 | Clear | — |
| Sigstore | Apache-2.0 | Clear | — |
| SPIFFE / SPIRE | Apache-2.0 | Clear | — |
| libp2p (Rust) | MIT / Apache-2.0 | Clear | — |
| LangGraph | MIT | Clear | — |
| immudb | Apache-2.0 | Clear | — |
| AGNTCY (SHADI, SLIM, Observe) | Apache-2.0 | Clear | — |
| Agentic Resource Registry / Observal | Apache-2.0 | Clear | — |
| `globset` | MIT / Apache-2.0 | Clear | — |
| `secrecy` | MIT / Apache-2.0 | Clear | — |
| `subtle` | BSD-3-Clause | Clear | BSD-3-Clause is compatible with Apache-2.0. Must be an explicit direct dependency — do not rely on the transitive via `ed25519-dalek`. |
| `uuid` | MIT / Apache-2.0 | Clear | — |
| `rust_decimal` | MIT | Clear | — |
| `thiserror` | MIT / Apache-2.0 | Clear | — |
| **Olas (Autonolas)** | **LGPL-3.0** | **Caution — not hard to replace** | Compatible with Apache-2.0 only when integrated via adapter boundary — never statically embedded. The Tier 3 adapter pattern already enforces this; do not change the integration model. If the license becomes a constraint, the settlement adapter can point to any other on-chain bridge or be dropped without touching the kernel. |
| **OpenBao** | **MPL-2.0** | **Caution — not hard to replace** | File-level copyleft: binary integration with Apache-2.0 is permitted, but any modifications to OpenBao source files must be released under MPL-2.0. Treat as read-only integration; never fork or patch OpenBao within this repository. Not load-bearing: `urace-crypto` handles key lifecycle natively; OpenBao is a convenience upgrade warranted only at enterprise scale and can be dropped without structural impact. |

---

## 6. Agent Change Controls & Constraints

To prevent architectural drift during implementation, the AI agent must obey these operational constraints:

* **No Speculative Rewrites:** Never delete or rewrite a functioning URACE module until its replacement passes full behavioral equivalence and regression tests. This applies in particular to `urace-authority`, `urace-ledger`, `urace-settlement`, `urace-qualification`, and `urace-p2p`, all of which carry closed security invariants per CLAUDE.md.
* **No Dependency Bloat:** Do not add Tier 2/3 libraries (`Temporal`, `Cedar`, `SPIFFE`, `libp2p`, `immudb`, `LangGraph`, `Mesh-LLM`, `Olas`) as mandatory runtime imports in the core kernel package. Use dynamic plugin loading or clean dependency injection.
* **No Lango Dependencies:** Do not import or depend on `langoai/lango` (archived August 22, 2026). Study patterns only.
* **No Phase Skip:** Do not begin writing external adapters (Phase 4) before native governance contracts (Phase 2–3) are verified. The Phase 1 audit is complete (§1a); start at Phase 2.
* **No Self-Certification Path:** An executor returning `status: success` without admissible evidence (tagged `deterministic_test`, `independent_validator`, `cryptographic_attestation`, or `human_approval`) must not pass the acceptance gate or earn UCR. This is the highest regression risk in the current codebase.
* **No HEAD = Accepted State:** `git HEAD` must never advance the canonical accepted product state without passing the Quality & Acceptance Gate. The `AcceptedStateResolver` must be built before any autonomous code-modification executor is wired in.
* **No UCR → Authority coupling:** UCR balance must remain decoupled from governance/consensus trust weight. This is unverified at the kernel level and must be tested explicitly (DoD §7.7).
* **No P2P marketplace by default:** Keep `ENABLE_P2P_MARKETPLACE=false` until single-node accounting invariants pass all tests.
* **Documentation Sync:** Update `README.md` and `docs/spec/` to accurately reflect the new Governance-First Composition architecture, ownership splits, and remove obsolete claims. Per CLAUDE.md, documentation and implementation must land in the same PR.

---

## 7. Definition of Done (Verification Criteria)

The implementation update is complete only when automated tests verify all nine conditions:

1. **Minimal Kernel Boot:** URACE starts, loads Intent, executes a bounded task via a single executor, validates evidence, updates Accepted Product State, and checkpoints without any Tier 2/3 services running.
2. **Authority Boundary Enforcement:** An adversarial test where an executor attempts to modify a protected governance file or out-of-scope directory is blocked, quarantined, and rejected before state acceptance.
3. **Self-Certification Prevention:** A mock executor returning `status: success` with fabricated or missing test evidence is rejected by the Evidence Admissibility Engine and receives zero UCR reward.
4. **Crash Recovery & Continuity:** Killing the URACE process mid-cycle and restarting restores the exact authoritative checkpoint and resumes the lifecycle without duplicating side effects or losing Intent alignment.
5. **Cross-Executor Reconciliation:** Two concurrent executor results (one valid, one based on a stale baseline or conflicting change) are accurately reconciled without corrupting the Accepted Product State.
6. **Budget & Cost Enforcement:** Exceeding allocated execution tokens/cost immediately pauses autonomous continuation, reconciles actual metered cost, and requires explicit re-authorization.
7. **UCR & Trust Separation:** Accumulating UCR balance does not increase an agent's governance authority or bypass quality-gate acceptance checks.
8. **Executor & P2P Replaceability:** Swapping the default executor between Native Fallback and OpenHands—or toggling optional `libp2p`/`Olas` adapters—requires zero changes to Intent, Authority, Evidence, or Acceptance modules.
9. **MCP §62z Surface Closed:** Every tool in `urace-mcp/tools.rs` classified as a qualifying action by `is_qualifying_mcp_tool()` is verified to call `urace-authority::authority` before execution; a test client invoking a qualifying tool without a valid authority token receives a hard rejection, not a silent pass.

---

## 8. Required Agent Completion Report

Upon finishing the implementation, provide a concise technical summary structured as follows:

1. **Audit Classification Summary:** Modules preserved, refactored into adapters, or deprecated.
2. **Kernel & Economic Hardening Changes:** Files modified to implement `AcceptedStateResolver`, `EvidenceAdmissibility`, `ReconciliationEngine`, `ExecutorAdapter`, and native Cost/UCR controls.
3. **Integration Status:** Verification results for OpenHands, OpenTelemetry, and optional Tier 2/3 adapter boundaries.
4. **Verification Matrix:** Pass/fail evidence against each of the 9 Definition of Done criteria.