# URACE: Architectural Audit, Strategic Verdict & Agent Implementation Specification

**Document Purpose:** Drop-in architectural analysis and executable implementation guide for an autonomous coding agent.  
**Source Context:** Comparative implementation-level audit (URACE vs. Autonolas/Olas vs. Lango) and architectural refinement analysis.  
**Core Mandate:** *Thin in infrastructure, not thin in governance.* URACE must evolve into a minimal, persistent, implementation-agnostic Product-governance kernel that composes interchangeable open-source execution and infrastructure tools while retaining exclusive authority over Intent, Authority, Lifecycle, Evidence, Acceptance, and Reconciliation.

---

## 1. Executive Verdict & Strategic Positioning

### 1.1 Overall Verdict
**Approved with structural conditions.** URACE occupies a uniquely defensible architectural position: governing the continuous evolution of a software product across interchangeable executors, sessions, and models. However, attempting to build an entire standalone stack (custom coding agents, inference meshes, workflow engines, and cryptographic/P2P primitives) creates unsustainable engineering bloat and delays end-to-end validation.

* **What Olas answers:** *How do we coordinate and economically operate decentralized autonomous services?* (Strongest on-chain registries, staking, and Tendermint consensus).
* **What Lango answers:** *How do we provide a capable, secure, integrated runtime environment for local/networked agents?* (Strongest integrated runtime, observability, and sandboxing—**however, archived on August 22, 2026**, making it unsuitable as a foundational dependency).
* **What URACE answers:** *How do we continuously evolve a Product while preserving its authoritative direction, constraints, evidence, and acceptance criteria?*

### 1.2 Foundational Architectural Invariants
Any implementation adjustments performed by the AI agent must strictly enforce these invariants:

1. **Governance-First Composition:** URACE owns the *decisions* (why, what, under whose authority, at what cost, with what evidence, and whether accepted); external OSS owns the *mechanics* (how code is edited, how workflows persist, how models infer).
2. **Capability Delegation Without Governance Delegation:** External systems may execute tasks, route inference, or persist workflows, but they **never** acquire authority to redefine Product Intent, expand their own scope, weaken acceptance criteria, or approve their own work.
3. **Minimum Viable Native Kernel:** URACE must be able to bootstrap and run a complete evolution cycle using only its native governance kernel, persistent state, and a single executor—without requiring the entire optional ecosystem.
4. **Reuse Before Reinvention & Replaceable Infrastructure:** Prefer mature, interoperable open-source tools behind strict adapter contracts. No external tool may become an unreplaceable architectural lock-in.
5. **Execution Success $\neq$ Product Acceptance:** A passing test suite, a clean Git commit, or a signed attestation from an executor is merely a *claim* or *evidence input*, never automatic proof of valid Product evolution.

---

## 2. Assessment Rationale: What Was Evaluated, Considered & Decided

| Domain / System | Why It Was Assessed | Key Considerations & Trade-offs | Verdict |
| :--- | :--- | :--- | :--- |
| **URACE Core** | Evaluate existing implementation maturity vs. architectural claims (`joaoalbertocsjunior/URACE`). | Strong lifecycle, quarantine, cartel/Sybil detection, and ledger concepts, but README notes *"Not Ready for General Use."* Biggest risk is failing to prove end-to-end reliability across restarts and adversarial inputs. | **Retain & Harden** as a focused 6-component governance kernel. |
| **OpenHands** | Evaluate as primary software engineering executor (`Software Agent SDK`). | Directly handles repo manipulation, terminal execution, file edits, and testing behind a clean REST/WebSocket boundary. Eliminates need for custom coding agents. | **Adopt as Default** software executor. |
| **LangGraph** | Evaluate for stateful, multi-step agent workflow orchestration. | Excellent for durable graphs, checkpoints, and human-in-the-loop inside a bounded task, but must not compete with URACE's outer lifecycle or Temporal. | **Adopt as Optional** inner-task workflow executor. |
| **Mesh-LLM** | Evaluate for distributed inference and resource-aware model routing. | Exposes OpenAI-compatible API for pooled compute and Mixture-of-Agents. Public meshes pose data confidentiality and peer-trust risks. | **Adopt as Optional** inference backend (default to private mesh). |
| **Olas (Autonolas)** | Evaluate for decentralized execution, consensus, and on-chain economy. | Unmatched on-chain registries, staking, and multisig service coordination, but introduces heavy deployment complexity and framework coupling. | **Keep as Optional** adapter for external decentralized services. |
| **Lango** | Evaluate as a full-featured integrated agent runtime (`langoai/lango`). | Impressive observability (`RunLedger`), security (KMS, sandboxing), and interoperability (MCP/A2A), **but repository was archived (read-only) on Aug 22, 2026**. | **Reject as Dependency.** Study and borrow patterns only. |
| **Temporal** | Evaluate for crash recovery and persistent long-running lifecycle execution. | Solves worker crashes, retries, and timers natively. Must act strictly as durable execution mechanics, never as lifecycle authority. | **Tier 2 Priority:** Evaluate early for lifecycle durability. |
| **Cedar / OPA** | Evaluate to replace custom policy/authorization evaluation logic. | Cedar fits Principal-Action-Resource-Context; OPA fits general policy-as-code. Avoid running both simultaneously without clear separation. | **Tier 2 Priority:** Map existing semantics; adopt one adapter. |
| **in-toto / Sigstore** | Evaluate for verifiable execution provenance and artifact signing. | Proves *who* ran *what* process and artifact integrity, though does not prove alignment with Product Intent. | **Tier 2 Priority:** Adopt for evidence provenance/signing. |
| **OpenTelemetry** | Evaluate to standardize traces, metrics, and logs across external executors. | Eliminates custom observability stacks; enables end-to-end correlation via URACE IDs (`Lifecycle`, `Intent`, `Operation`, `Executor`, `Evidence`). | **Tier 1 Priority:** Adopt immediately as standard. |
| **SPIFFE/SPIRE, libp2p, immudb, OpenBao** | Evaluate to eliminate custom identity, P2P transport, ledger, and secrets code. | High value at scale, but premature adoption creates severe dependency bloat for a minimal installation. | **Tier 3 / Conditional:** Introduce only via optional adapters when scale demands. |

---

## 3. Target Architecture: Native Kernel vs. External Stack

### 3.1 The Six Native URACE Kernel Components
The AI agent must consolidate native URACE logic around these six non-negotiable subsystems:

1. **Intent Resolver:** Maintains authoritative Product purpose, constraints, priorities, and evolution boundaries. Executors can propose Intent updates, never authorize them.
2. **Authority & Delegation Engine:** Enforces default-deny policies, least-privilege scoping, delegation expiration, and human supremacy. Prevents self-escalation during self-evolution.
3. **Lifecycle Engine:** Controls continuous evolution (Plan $\rightarrow$ Select $\rightarrow$ Delegate $\rightarrow$ Evaluate $\rightarrow$ Accept/Reject $\rightarrow$ Checkpoint $\rightarrow$ Continue) independently of executor sessions.
4. **Evidence Admissibility Engine:** Distinguishes *evidence existence* from *evidence sufficiency*. Evaluates provenance, detects contradictions/fabrications, and rejects self-certified claims.
5. **Quality & Acceptance Engine:** Evaluates quality deltas, detects regressions, enforces acceptance thresholds, triggers rollbacks, and updates the canonical **Accepted Product State**.
6. **Cross-Executor Reconciliation Engine:** Resolves multi-executor outputs across 7 dimensions: Baseline, Authority, Artifact, Evidence, Intent, Resource, and Acceptance.

### 3.2 Architecture Flow & Boundary

```text
[ PRODUCT / REALITY / HUMAN INTENT ]
                 │
                 ▼
┌─────────────────────────────────────────────────────────┐
│                URACE GOVERNANCE KERNEL                  │
│  Intent │ Authority │ Lifecycle │ Evidence │ Acceptance │
│  Reconciliation │ Native Economic & Resource Accounting │
└───────────────────────────┬─────────────────────────────┘
                            │ Bounded Work Request
                            │ (Scoped Auth, Budget, Baseline Ref)
                            ▼
┌─────────────────────────────────────────────────────────┐
│              UNIVERSAL EXECUTOR CONTRACT                │
└───┬───────────────────────┬─────────────────────────┬───┘
    │                       │                         │
    ▼                       ▼                         ▼
[OpenHands]            [LangGraph]                 [Olas]
(Default Code)      (Complex Graphs)         (Decentralized)
    │                       │                         │
    └───────────────────────┼─────────────────────────┘
                            │ Optional Inference
                            ▼
                       [Mesh-LLM]
                            │
                            ▼
        (Execution Artifacts, Logs, Attestations)
                            │
                            ▼
┌─────────────────────────────────────────────────────────┐
│           URACE VERIFICATION & ACCEPTANCE               │
│  1. Admissibility Check (in-toto / Sigstore / Tests)    │
│  2. 7-Point Reconciliation & Quality Gate               │
│  3. Accepted Product State Update & Checkpoint          │
│  4. Economic Settlement & Next Cycle Continuation       │
└─────────────────────────────────────────────────────────┘
```

### 3.3 Tiered Stack Classification
* **Tier 1 (Core Foundation — Required for MVP):** URACE Governance Kernel, Universal Executor Contract, Durable State Storage, OpenHands (default software executor), OpenTelemetry (observability), Minimal Native Fallback Executor (bootstrap/diagnostics).
* **Tier 2 (High-Value Hardening — Adopt Post-Audit):** Temporal (lifecycle durability), Cedar or OPA (policy evaluation), in-toto + Sigstore (provenance & signing), SPIFFE/SPIRE (workload identity).
* **Tier 3 (Specialized / Optional Adapters):** LangGraph, Mesh-LLM, Olas, libp2p, NATS, immudb, OpenBao, Prometheus/Grafana.

---

## 4. Identified Implementation Gaps & Risks (Must Address)

The audit identified **six critical under-specified areas** in the current repository that prevent production readiness:

| ID | Risk / Gap | Severity | Failure Consequence | Required Engineering Treatment |
| :--- | :--- | :--- | :--- | :--- |
| **G-01** | **Ambiguous Accepted-State Resolution** | **Critical** | Repository `HEAD` or an executor's local commit gets conflated with the authoritative Product state; executors work on stale baselines. | Implement a deterministic `AcceptedStateResolver` that tracks canonical baselines, applied Intent revisions, and pending vs. accepted diffs separately from raw Git `HEAD`. |
| **G-02** | **Conceptual Reconciliation Logic** | **Critical** | Two individually valid executor outputs merge into a broken product state, or conflicting evidence is silently ignored. | Implement explicit 7-stage reconciliation: (1) Baseline, (2) Authority, (3) Artifact, (4) Evidence, (5) Intent, (6) Resource, (7) Acceptance. |
| **G-03** | **Missing Evidence Admissibility Rules** | **Critical** | Executor self-reports, LLM confidence scores, or valid signatures on bad code are treated as proof of Product improvement. | Implement an admissibility classifier separating *Claims* (executor logs), *Process Proofs* (in-toto/tests), and *Authoritative Decisions* (independent validation/human approval). |
| **G-04** | **Boundary Authority Leakage** | **Critical** | Scope restrictions in a work request are advisory only; an executor modifies out-of-scope files, leaks secrets, or escalates privileges. | Bind work requests to scoped credentials, restricted workspaces, strict tool allowlists, hard timeouts, and idempotent cancellation/retry tokens. |
| **G-05** | **Unbounded Resource Consumption** | **High** | Autonomous continuation loops exhaust API/compute budgets or issue rewards for circular/collusive work. | Keep budget allocation, cost reconciliation, and quality-gated reward settlement strictly native inside URACE; halt continuation when budgets exhaust. |
| **G-06** | **Implicit Failure Semantics** | **High** | Process crashes, provider outages, or partial outputs corrupt lifecycle state or cause infinite retry loops. | Implement explicit state-machine transitions for all 10 failure modes (see Section 5.3). |

---

## 5. Phased Agent Work Order

Execute the following phases **sequentially**. Do not skip the audit phase or begin writing external adapters before the native governance contracts are verified.

### Phase 1: Repository Audit & Component Classification (Read-Only Analysis)
1. Inspect the existing URACE codebase (`docs/spec/runtime.md`, `docs/LATEST.md`, `docs/security/security-model.md`, and source modules).
2. Classify every existing module into one of four buckets:
   * **Core Governance:** Intent, Authority, Lifecycle, Evidence, Acceptance, Reconciliation, Economic Ledger $\rightarrow$ *Preserve & Harden*.
   * **Generic Infrastructure:** Custom LLM routers, raw P2P transport, custom workflow schedulers, custom crypto/logging $\rightarrow$ *Flag for Adapter Replacement*.
   * **Specialized Differentiator:** Quarantine, Sybil/Cartel detection, artifact sanitization $\rightarrow$ *Preserve & Integrate into Evidence/Trust*.
   * **Redundant / Dead Code:** Unreferenced experimental stubs $\rightarrow$ *Flag for Removal after test verification*.
3. Output a mapping table of existing files to these four classifications before modifying core logic.

### Phase 2: Harden Core Kernel Contracts (Addresses G-01, G-02, G-03, G-04)
1. **Implement `AcceptedStateResolver`:**
   * Define canonical state schema containing: `product_state_id`, `baseline_commit_hash`, `active_intent_revision`, `accepted_contributions[]`, and `pending_candidates[]`.
   * Ensure repository `HEAD` can never advance the canonical state without passing the Quality & Acceptance Gate.
2. **Implement `EvidenceAdmissibility` Pipeline:**
   * Tag all incoming evidence with `source_type` (`executor_claim`, `deterministic_test`, `independent_validator`, `cryptographic_attestation`, `human_approval`).
   * Enforce rule: *No contribution can pass acceptance solely on `executor_claim` evidence.*
3. **Implement 7-Stage `ReconciliationEngine`:**
   * Validate incoming results sequentially across: Baseline match $\rightarrow$ Authority grant validity $\rightarrow$ Artifact merge/compatibility $\rightarrow$ Evidence admissibility $\rightarrow$ Intent alignment $\rightarrow$ Resource budget compliance $\rightarrow$ Combined quality delta.
4. **Enforce Self-Evolution Guardrails:**
   * Hardcode protected governance paths (Intent definitions, Authority rules, Acceptance thresholds, Kernel invariants) as read-only for autonomous executors unless an explicit, signed human override token is present.

### Phase 3: Formalize Universal Executor Contract & Failure Semantics (Addresses G-04, G-06)
1. Define a strict, language-typed `ExecutorAdapter` interface:
   * `capabilities() -> list[Capability]`
   * `submit(work_request: BoundedWorkRequest) -> ExecutionHandle`
   * `status(handle: ExecutionHandle) -> ExecutionStatus`
   * `collect(handle: ExecutionHandle) -> ExecutionResult` (returns artifacts, raw logs, resource usage metrics, and provenance metadata)
   * `cancel(handle: ExecutionHandle) -> CancellationReceipt`
2. Ensure `BoundedWorkRequest` includes: `request_id` (idempotency key), `intent_ref`, `authority_token`, `allowed_paths[]`, `forbidden_paths[]`, `max_budget`, `timeout_seconds`, and `baseline_state_id`.
3. Implement deterministic failure handling in the Lifecycle Engine:
   * *Provider/Network Outage* $\rightarrow$ Exponential backoff retry within `max_budget`.
   * *Executor Crash* $\rightarrow$ Checkpoint recovery and task reassignment.
   * *Invalid Output / Failed Gate* $\rightarrow$ Reject candidate, record negative evidence, re-plan if budget permits.
   * *Insufficient Evidence* $\rightarrow$ Set state to `DEFERRED_PENDING_VERIFICATION`; trigger independent validation task.
   * *Policy/Scope Violation* $\rightarrow$ Immediate `BLOCK` + quarantine artifact + revoke delegation token.
   * *Budget Exhausted / Explicit User Pause* $\rightarrow$ Clean checkpoint and transition to `PAUSED_AWAITING_AUTHORIZATION`.

### Phase 4: Implement Tier 1 Integrations
1. **OpenHands Adapter:** Build the default software-engineering adapter implementing `ExecutorAdapter` via OpenHands' Agent Server / Software Agent SDK. Bind workspace root strictly to an isolated branch/sandbox matching `baseline_state_id`.
2. **Native Bootstrap Fallback:** Retain a lightweight deterministic native executor for environment diagnostics, health checks, and offline bootstrapping.
3. **OpenTelemetry Instrumentation:** Emit standardized spans and metrics across all lifecycle transitions, tagged with `urace.lifecycle_id`, `urace.intent_id`, `urace.operation_id`, `urace.executor_id`, and `urace.state_id`.

### Phase 5: Progressive Tier 2 & Tier 3 Adapter Scaffolding
1. Create pluggable, **optional** adapter interfaces (disabled by default in minimal config) for:
   * **Durability:** Temporal workflow wrapper for outer lifecycle persistence.
   * **Policy:** Cedar/OPA external policy decision point (PDP) adapter.
   * **Provenance:** in-toto attestation generator and Sigstore artifact verifier.
   * **Extended Executors/Inference:** LangGraph (for multi-step internal sub-workflows), Mesh-LLM (OpenAI-compatible endpoint adapter defaulting to private mesh), and Olas (external service wrapper).
2. Verify that URACE boots, passes all governance tests, and completes a full evolution cycle with **all Tier 2 and Tier 3 adapters disabled**.

---

## 6. Agent Change Controls & Constraints

To prevent architectural drift during implementation, the AI agent must obey these operational constraints:

* **No Speculative Rewrites:** Never delete or rewrite a functioning URACE module until its replacement passes full behavioral equivalence and regression tests.
* **No Dependency Bloat:** Do not add Tier 2/3 libraries (Temporal, Cedar, SPIFFE, libp2p, immudb, LangGraph, Mesh-LLM, Olas) as mandatory runtime imports in the core kernel package. Use dynamic plugin loading or clean dependency injection.
* **No Lango Dependencies:** Do not import or depend on `langoai/lango` (archived repository).
* **Documentation Sync:** Update `README.md` and `docs/spec/` to accurately reflect the new Governance-First Composition architecture and remove obsolete claims.

---

## 7. Definition of Done (Verification Criteria)

The implementation update is complete only when automated tests verify all seven conditions:

1. **Minimal Kernel Boot:** URACE starts, loads Intent, executes a bounded task via a single executor, validates evidence, updates Accepted Product State, and checkpoints without any Tier 2/3 services running.
2. **Authority Boundary Enforcement:** An adversarial test where an executor attempts to modify a protected governance file or out-of-scope directory is blocked, quarantined, and rejected before state acceptance.
3. **Self-Certification Prevention:** A mock executor returning `status: success` with fabricated or missing test evidence is rejected by the Evidence Admissibility Engine.
4. **Crash Recovery & Continuity:** Killing the URACE process mid-cycle and restarting restores the exact authoritative checkpoint and resumes the lifecycle without duplicating side effects or losing Intent alignment.
5. **Cross-Executor Reconciliation:** Two concurrent executor results (one valid, one based on a stale baseline or conflicting change) are accurately reconciled without corrupting the Accepted Product State.
6. **Budget Enforcement:** Exceeding allocated execution tokens/cost immediately pauses autonomous continuation and requires explicit re-authorization.
7. **Executor Replaceability:** Swapping the default executor between the Native Fallback and the OpenHands adapter requires zero changes to Intent, Authority, Evidence, or Acceptance modules.

---

## 8. Required Agent Completion Report

Upon finishing the implementation, provide a concise technical summary structured as follows:
1. **Audit Classification Summary:** Modules preserved, refactored into adapters, or deprecated.
2. **Kernel Hardening Changes:** Files modified to implement `AcceptedStateResolver`, `EvidenceAdmissibility`, `ReconciliationEngine`, and `ExecutorAdapter`.
3. **Integration Status:** Verification results for OpenHands, OpenTelemetry, and optional adapter boundaries.
4. **Verification Matrix:** Pass/fail evidence against each of the 7 Definition of Done criteria.