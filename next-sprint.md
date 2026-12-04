# URACE Sprint 2 — Execution Loop Closure & Hardening

**Sprint start:** 2026-12-04
**Primary objective:** Close the end-to-end execution loop using a hermetic mock OpenHands server, so a real `BoundedWorkRequest` traverses the full governance pipeline and lands in `AcceptedProductState` — no live external service required.
**Secondary objectives:** Complete the two deferred Sprint 1 items (G-10 anti-collusion graph rule, `GovernanceGuard` signature verification) and synchronise all documentation with the implemented architecture.

---

## Context: What Sprint 1 Delivered

Sprint 1 (archived at `docs/sprints/2026-12-04-sprint-1-governance-kernel-hardening.md`) closed all eleven G-01 through G-11 implementation gaps, scaffolded Tier 2/3 adapter interfaces, and verified all nine §7 Definition of Done criteria. Every governance kernel component now exists and has unit tests.

**What is still missing:** No live execution cycle has ever run. The OpenHands adapter speaks HTTP but was never pointed at a real (or mock) server. The kernel's closed loop — submit work → collect result → admit evidence → reconcile → accept state — has been verified component-by-component but never end-to-end.

---

## Sprint 2 Work Order

Execute phases in order. Phase 1 is the primary deliverable. Phases 2–3 are parallel to Phase 1 steps that do not share files.

---

### Phase 1: Hermetic Execution Loop (Primary)

**Goal:** A single integration test proves that URACE can govern a complete improvement cycle from BoundedWorkRequest dispatch to AcceptedProductState advance, using a mock OpenHands server that runs in-process.

#### 1.1 — Mock OpenHands HTTP server (new: `urace-executor/src/mock_openhands_server.rs`)

Build a minimal `axum`-based HTTP server that implements the subset of the OpenHands Agent Server API surface used by `OpenHandsAdapter`:

| Endpoint | Behaviour |
|---|---|
| `POST /api/conversations` | Returns a fixed `conversation_id` |
| `GET /api/conversations/{id}` | Returns `status: stopped` after one poll |
| `GET /api/conversations/{id}/events` | Returns one `AgentStateChanged(FINISHED)` event and one `Observation` event carrying a canned file patch and test output |

The server must:
- Bind to a random OS-assigned port (`TcpListener::bind("127.0.0.1:0")`).
- Run in a background `tokio` task; shut down when the test drops its handle.
- Be gated behind `#[cfg(test)]` — never compiled into release builds.

No external OpenHands binary required.

#### 1.2 — Wire `OpenHandsAdapter` to accept a configurable base URL

`OpenHandsAdapter` currently hardcodes `executor_endpoint`. Change it to accept `base_url: String` in its constructor so tests can inject the mock server's address. Keep the production path unchanged (reads from operator config).

#### 1.3 — End-to-end integration test (new: `core/crates/urace/tests/e2e_execution_loop.rs`)

The test must exercise the full path in one test binary, no external processes:

```
MockOpenHandsServer::start()
  → BoundedWorkRequestBuilder::new(…).build()
  → OpenHandsAdapter::submit(req)
  → OpenHandsAdapter::collect(handle)        // polls mock until FINISHED
  → EvidenceAdmissibilityPipeline::assess()  // artifact hash from collect result
  → ReconciliationEngine::reconcile()        // 7-stage check
  → AcceptedStateResolver::accept_candidate()
  → assert snap.seq == 1
  → assert snap.accepted_contributions[0].work_id == expected
```

Pass criteria:
- `AcceptedProductState.seq` advances to 1.
- One accepted contribution recorded.
- Zero UCR minted for ExecutorClaim-only evidence (verify via negative test variant).
- Budget overrun (mock returns `tokens_used` above cap) → `ReconciliationVerdict::Rejected { stage: Resource }`.

#### 1.4 — `OpenHandsAdapter` collect loop hardening

The existing stub polls once. Harden it to:
- Poll with configurable `poll_interval_ms` (default 2000 ms, test override 10 ms).
- Respect `BoundedWorkRequest.timeout_seconds` — return `LifecycleFailureMode::Timeout` if the deadline is exceeded before `FINISHED`.
- Parse `tokens_used` from the events response and populate `ExecutionResult.tokens_used` and `actual_cost_usd` (apply the workspace cost model from `urace-cost`).

---

### Phase 2: Deferred Sprint 1 Items (Parallel to Phase 1)

#### 2.1 — G-10: Reputation graph-edge anti-collusion rule

**Location:** `urace-qualification/src/evidence_admissibility.rs`

Add a new check to `EvidenceAdmissibilityPipeline::assess()` for `IndependentValidator` records:

> If `submitter_peer_id` is `Some(s)` and `validator_peer_id` is `Some(v)` and `v != s` (self-validation is already caught), check whether `s` and `v` share a known reputation graph edge. If they do, return `Err(Collusion { submitter, validator })`.

Implementation path:
- Add `CollisionDetector` trait to `urace-p2p/src/peer_admission.rs` (single method: `shares_edge(a: &str, b: &str) -> bool`).
- `EvidenceAdmissibilityPipeline::assess()` takes an `Option<&dyn CollisionDetector>` parameter (breaking change — update all call sites).
- Default (no detector supplied) → no collusion check (backward-compatible for single-node mode).
- Add `NoOpCollisionDetector` returning `false` always.
- Add a test: two peers that share an edge → `Err(Collusion)`; two unrelated peers → `Ok(())`.

Add `EvidenceAdmissibilityError::Collusion { submitter_peer_id, validator_peer_id }` variant.

#### 2.2 — `GovernanceGuard` signature verification

**Location:** `urace-authority/src/governance_guard.rs`

The `// TODO: wire urace-crypto::verify_ed25519 — Phase 3` stub in `check_path()` must be replaced with a real Ed25519 signature check:

- Import `urace-crypto` (add dep to `urace-authority/Cargo.toml`).
- Call `urace_crypto::verify_ed25519(operator_pubkey, message_bytes, &token.signature_hex)` where `message_bytes = token_id || path || issued_at_secs || expires_at_secs` (pipe-delimited, UTF-8).
- `GovernanceGuard::check_path()` gains an `operator_pubkey: &[u8]` parameter.
- The existing stub tests become `#[ignore]` with a comment explaining they use a placeholder key; add a new test that generates a real Ed25519 keypair, signs a token, and verifies admission.
- Keep the `HumanOverrideToken` struct unchanged (signature_hex field already carries the Ed25519 signature).

---

### Phase 3: Documentation Sync (Parallel to Phases 1–2)

§6 of Sprint 1 mandated that implementation and documentation land together. This was deferred. Close it now.

#### 3.1 — `README.md` rewrite

The current README describes a pre-audit architecture. Replace it to accurately reflect:
- The six native governance kernel components and their crate homes.
- The §62z authority boundary (one paragraph, plain language).
- Tier 1 / Tier 2 / Tier 3 stack classification.
- Quickstart: `cargo build && cargo test` (all tests pass, no external services needed).
- Architecture diagram (text-art from Sprint 1 §3.3, adapted).
- Remove all claims about components that no longer exist in the described form.

Do not add marketing language. Keep it factual and terse.

#### 3.2 — `docs/spec/` update

The spec files in `docs/spec/` predate the governance kernel work. Update or create:

- `docs/spec/governance-kernel.md` — the six subsystems, their crate mappings, and the invariants they enforce. Cross-reference CLAUDE.md.
- `docs/spec/executor-contract.md` — `ExecutorAdapter` trait, `BoundedWorkRequest` fields, `BoundedWorkRequestBuilder` usage, and what properties are enforced at the boundary.
- `docs/spec/evidence-admissibility.md` — `SourceType` taxonomy, admissibility rules, `EvidenceAdmissibilityPipeline` behaviour, G-10 graph-edge rule.
- `docs/spec/accepted-state.md` — `AcceptedStateResolver` invariants, seq monotonic tamper detection, the relationship between `git HEAD` and canonical accepted state.

Do not document features not yet implemented. Cross-link to the archived Sprint 1 plan for historical context.

---

## Deferred to Sprint 3 (do not begin)

The following items are explicitly out of scope for Sprint 2. They are recorded here to prevent scope creep.

| Item | Reason deferred |
|---|---|
| Live OpenHands endpoint integration | Requires a running OpenHands Agent Server; mock-first path proves the contract first |
| Temporal lifecycle durability adapter | Requires a live Temporal server; no value until the execution loop is proven hermetically |
| Cedar / OPA policy adapter wiring | Requires a policy definition corpus; cannot be meaningfully tested without it |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated; premature |
| `immudb` / `OpenBao` integration | Tier 3; append-only ledger and `urace-crypto` key lifecycle are sufficient at this scale |
| Multi-peer live network test | Requires at least two nodes; single-node hermetic loop is the prerequisite |
| Sigstore bundle cryptographic verification | Requires network access to Sigstore transparency log or a local Rekor; structural verification (Phase 5) is sufficient for now |
| `urace-net` STUN/NAT wiring to `TransportAdapter` | Blocked on multi-peer work above |

---

## Definition of Done — Sprint 2

Sprint 2 is complete when **all** of the following pass in CI with no external services:

1. `cargo test --test e2e_execution_loop` — full governance loop via mock server; `seq == 1`; budget overrun rejected at stage Resource.
2. `cargo test --test dod` — all 9 Sprint 1 DoD criteria still pass (no regression).
3. `cargo test -p urace-qualification` — G-10 collusion variant: two edge-sharing peers → `Err(Collusion)`.
4. `cargo test -p urace-authority` — real Ed25519 token accepted; forged signature rejected; expired token rejected.
5. `cargo build` — full workspace, clean, zero errors.
6. `docs/spec/` contains the four new spec files; `README.md` describes the implemented architecture.

---

## Dependency Selection & License Notes

No new external crates are required for Phases 1 or 2. Phase 1 uses `axum` (already a workspace dep via `urace-web`) for the mock server. Phase 2 uses `urace-crypto` (already in-workspace). No license evaluation needed.

If a future sprint introduces `tempfile` as a test-only dep outside `urace`, add it to `[dev-dependencies]` only — not `[workspace.dependencies]`.
