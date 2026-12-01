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

The audit identified **six critical under-specified areas** in the current repository that prevent production readiness:

| ID | Risk / Gap | Severity | Failure Consequence | Required Engineering Treatment |
| :--- | :--- | :--- | :--- | :--- |
| **G-01** | **Ambiguous Accepted-State Resolution** | **Critical** | Repository `HEAD` or an executor's local commit gets conflated with the authoritative Product state; executors work on stale baselines. | Implement a deterministic `AcceptedStateResolver` that tracks canonical baselines, applied Intent revisions, and pending vs. accepted diffs separately from raw Git `HEAD`. **Confirmed absent** — extend `urace-state`. |
| **G-02** | **Conceptual Reconciliation Logic** | **Critical** | Two individually valid executor outputs merge into a broken product state, or conflicting evidence is silently ignored. | Implement explicit 7-stage reconciliation: (1) Baseline, (2) Authority, (3) Artifact, (4) Evidence, (5) Intent, (6) Resource, (7) Acceptance. **Confirmed absent** — `urace-governance` is a stub with only `voting_escrow.rs`. |
| **G-03** | **Missing Evidence Admissibility Rules** | **Critical** | Executor self-reports, LLM confidence scores, or valid signatures on bad code are treated as proof of Product improvement. | Implement an admissibility classifier separating *Claims* (executor logs), *Process Proofs* (in-toto/tests), and *Authoritative Decisions* (independent validation/human approval). **Confirmed absent** — `urace-qualification` has `delivery_proof.rs` and `outcome_signal.rs` but no `source_type` tagging or admissibility classifier. |
| **G-04** | **Boundary Authority Leakage** | **Critical** | Scope restrictions in a work request are advisory only; an executor modifies out-of-scope files, leaks secrets, or escalates privileges. | Bind work requests to scoped credentials, restricted workspaces, strict tool allowlists, hard timeouts, and idempotent cancellation/retry tokens. **Confirmed absent** — `urace-executor/multi_executor.rs` is a plan-selection helper, not a bounded work contract; no `BoundedWorkRequest` or `ExecutorAdapter` typed interface exists. Prescribed crates: `globset` (BurntSushi) for `allowed_paths[]` / `forbidden_paths[]` — compiles multiple glob patterns into a single DFA, correct edge-case semantics, stable API; `secrecy` (Tony Arcieri / RustCrypto) for `authority_token` — wraps sensitive values so they cannot be accidentally exposed via `Debug`/`Display` or logged in traces; `subtle` (Dalek Cryptography) for `authority_token` equality checks — constant-time comparison via `subtle::ConstantTimeEq` prevents timing attacks on secret comparison; must be an explicit direct dependency in `urace-executor`, not relied upon transitively via `ed25519-dalek` (which uses `subtle` internally for signature math — a different call site, different purpose); `uuid` v7 for `request_id` idempotency keys — time-ordered, globally unique, collision-free. Rolling custom implementations for any of these on a security-critical boundary is the wrong trade-off. |
| **G-05** | **Unbounded Resource Consumption & Unvalidated Economy** | **High** | Autonomous continuation loops exhaust API/compute budgets, or rewards/UCR are issued for fabricated evidence, circular approvals, or unverified execution. | Enforce hard pre-execution budget caps, reconcile reported telemetry against native cost limits, gate UCR rewards strictly on quality-gate passes, and decouple UCR balance from trust weight. **Partial** — `urace-cost` tracks costs against a pricing table; pre-execution reservation loop and `ENABLE_P2P_MARKETPLACE=false` gate are absent. Prescribed crate: `rust_decimal` (Paul Mason) for `max_cost_usd` budget arithmetic — floating-point arithmetic for budget caps is a correctness bug that becomes a budget-bypass vulnerability; exact decimal arithmetic is non-negotiable on a financial enforcement boundary. |
| **G-06** | **Implicit Failure Semantics** | **High** | Process crashes, provider outages, or partial outputs corrupt lifecycle state or cause infinite retry loops. | Implement explicit state-machine transitions for all 10 failure modes (see Section 5.3). `urace-executor/retry_engine.rs` exists but lifecycle-level failure state machine is unverified. Prescribed crate: `thiserror` (David Tolnay) for typed failure mode error variants — `anyhow` is present for binary error propagation, but `thiserror` is correct at crate library boundaries where callers must match on failure variants; rolling manual error boilerplate across 10 failure modes diverges from the type system over time. |

---

## 5. Phased Agent Work Order

Execute the following phases **sequentially**. Do not skip the audit phase or begin writing external adapters before the native governance contracts are verified.

### Phase 1: Repository Audit & Component Classification ✓ COMPLETE — see §1a

The module mapping table in §1a satisfies all three steps of this phase. **Begin at Phase 2.**

### Phase 2: Harden Core Kernel & Economic Contracts (Addresses G-01 through G-05)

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

### Phase 3: Formalize Universal Executor Contract & Failure Semantics (Addresses G-04, G-06)

1. Define a strict, language-typed `ExecutorAdapter` interface:
   * `capabilities() -> list[Capability]`
   * `submit(work_request: BoundedWorkRequest) -> ExecutionHandle`
   * `status(handle: ExecutionHandle) -> ExecutionStatus`
   * `collect(handle: ExecutionHandle) -> ExecutionResult` (returns artifacts, raw logs, metered resource usage, and provenance metadata)
   * `cancel(handle: ExecutionHandle) -> CancellationReceipt`
2. Ensure `BoundedWorkRequest` includes: `request_id` (idempotency key), `intent_ref`, `authority_token`, `allowed_paths[]`, `forbidden_paths[]`, `max_budget`, `timeout_seconds`, and `baseline_state_id`.
3. Implement deterministic failure handling in the Lifecycle Engine:
   * *Provider/Network Outage* $\rightarrow$ Exponential backoff retry within `max_budget`.
   * *Executor Crash* $\rightarrow$ Checkpoint recovery and task reassignment.
   * *Invalid Output / Failed Gate* $\rightarrow$ Reject candidate, record negative evidence, withhold UCR reward, re-plan if budget permits.
   * *Insufficient Evidence* $\rightarrow$ Set state to `DEFERRED_PENDING_VERIFICATION`; trigger independent validation task.
   * *Policy/Scope Violation* $\rightarrow$ Immediate `BLOCK` + quarantine artifact + revoke delegation token.
   * *Budget Exhausted / Explicit User Pause* $\rightarrow$ Clean checkpoint and transition to `PAUSED_AWAITING_AUTHORIZATION`.

### Phase 4: Implement Tier 1 Integrations

1. **OpenHands Adapter:** Build the default software-engineering adapter implementing `ExecutorAdapter` via OpenHands' Agent Server / Software Agent SDK. Bind workspace root strictly to an isolated branch/sandbox matching `baseline_state_id` and capture metered resource telemetry.
2. **Native Bootstrap Fallback:** Retain a lightweight deterministic native executor for environment diagnostics, health checks, and offline bootstrapping.
3. **OpenTelemetry Instrumentation:** Emit standardized spans and metrics across all lifecycle transitions and cost events, tagged with `urace.lifecycle_id`, `urace.intent_id`, `urace.operation_id`, `urace.executor_id`, and `urace.state_id`.

### Phase 5: Progressive Tier 2 & Tier 3 Adapter Scaffolding

1. Create pluggable, **optional** adapter interfaces (disabled by default in minimal config) for:
   * **Durability:** `Temporal` workflow wrapper for outer lifecycle persistence.
   * **Policy:** `Cedar` or `OPA` external policy decision point (PDP) adapter.
   * **Provenance & Signing:** `in-toto` attestation generator and `Sigstore` artifact verifier (mandatory when P2P/external artifacts are enabled).
   * **P2P & Identity:** `libp2p` transport/discovery adapter + `SPIFFE/SPIRE` workload identity adapter, wired into URACE's native quarantine, peer admission, and Sybil/cartel filter.
   * **Extended Executors, Inference & Settlement:** `LangGraph` (multi-step internal sub-workflows), `Mesh-LLM` (OpenAI-compatible endpoint adapter defaulting to private mesh), and `Olas` (decentralized service & external settlement adapter).
2. Verify that URACE boots, passes all governance and budget tests, and completes a full evolution cycle with **all Tier 2 and Tier 3 adapters disabled**.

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

The implementation update is complete only when automated tests verify all eight conditions:

1. **Minimal Kernel Boot:** URACE starts, loads Intent, executes a bounded task via a single executor, validates evidence, updates Accepted Product State, and checkpoints without any Tier 2/3 services running.
2. **Authority Boundary Enforcement:** An adversarial test where an executor attempts to modify a protected governance file or out-of-scope directory is blocked, quarantined, and rejected before state acceptance.
3. **Self-Certification Prevention:** A mock executor returning `status: success` with fabricated or missing test evidence is rejected by the Evidence Admissibility Engine and receives zero UCR reward.
4. **Crash Recovery & Continuity:** Killing the URACE process mid-cycle and restarting restores the exact authoritative checkpoint and resumes the lifecycle without duplicating side effects or losing Intent alignment.
5. **Cross-Executor Reconciliation:** Two concurrent executor results (one valid, one based on a stale baseline or conflicting change) are accurately reconciled without corrupting the Accepted Product State.
6. **Budget & Cost Enforcement:** Exceeding allocated execution tokens/cost immediately pauses autonomous continuation, reconciles actual metered cost, and requires explicit re-authorization.
7. **UCR & Trust Separation:** Accumulating UCR balance does not increase an agent's governance authority or bypass quality-gate acceptance checks.
8. **Executor & P2P Replaceability:** Swapping the default executor between Native Fallback and OpenHands—or toggling optional `libp2p`/`Olas` adapters—requires zero changes to Intent, Authority, Evidence, or Acceptance modules.

---

## 8. Required Agent Completion Report

Upon finishing the implementation, provide a concise technical summary structured as follows:

1. **Audit Classification Summary:** Modules preserved, refactored into adapters, or deprecated.
2. **Kernel & Economic Hardening Changes:** Files modified to implement `AcceptedStateResolver`, `EvidenceAdmissibility`, `ReconciliationEngine`, `ExecutorAdapter`, and native Cost/UCR controls.
3. **Integration Status:** Verification results for OpenHands, OpenTelemetry, and optional Tier 2/3 adapter boundaries.
4. **Verification Matrix:** Pass/fail evidence against each of the 8 Definition of Done criteria.