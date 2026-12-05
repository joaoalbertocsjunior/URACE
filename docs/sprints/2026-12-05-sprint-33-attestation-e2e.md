# URACE Sprint 33 — Attestation + E2E

**Sprint start:** 2026-12-05
**Objective:** Three phases: fix the Sprint 32 intent mismatch bug, write the first full E2E integration test, and implement multi-peer attestation wire types from the Sprint 31 design.

---

## Phase 0: Sprint 32 Hotfix — `check_intent_mismatch`

**Bug:** `check_intent_mismatch` compares `disk_hash` against `accepted_state.active_intent_revision` ("v0" at genesis, never updated). Once any `state/intent.json` exists the hash never equals "v0" → mismatch fires permanently → planning suspended forever. `state/intent_acknowledged` is written by `set-intent` but never read.

**Fix:** Read `state/intent_acknowledged`. If its content equals `disk_hash`, treat as acknowledged.

```rust
let ack_path = ctx.root.join("state").join("intent_acknowledged");
let acknowledged_hash = std::fs::read_to_string(&ack_path).unwrap_or_default();
let mismatch = !disk_hash.is_empty()
    && disk_hash != acknowledged_hash   // operator has not acknowledged this revision
    && !stored_rev.is_empty()
    && disk_hash != stored_rev;         // also not matching accepted state revision
```

---

## Phase 1: E2E Integration Test

**Goal:** One test exercises the full chain from goal creation to `AcceptedStateStore` sequence advance.

The stub executor does not produce real artifacts, so the test drives the acceptance path directly after the cycle proves dispatch happened:

```
LoopContext::new (temp dir, test config)
    ↓
goal_store.create_goal(...)              // seed one goal
    ↓
run_one_cycle(ctx)                       // planning → work market task posted
    ↓
assert work_market.list_active().len() > 0
    ↓
// Drive acceptance manually (stub executor has no artifact output):
let cid = accepted_state.register_candidate(work_id, vec![])
let evidence = vec![DeterministicTest evidence]
let snap = accepted_state.accept_candidate(cid, true, &evidence, 0.9, None, 0.0)
    ↓
assert snap.seq == 1
assert snap.accepted_contributions[0].work_id == work_id
```

Test name: `e2e_goal_seeds_task_and_acceptance_advances_state`

---

## Phase 2: Multi-Peer Attestation Wire Types

New file: `core/crates/urace-p2p/src/attestation.rs`

Wire types (from Sprint 31 Design 1 + 2):

```rust
pub struct AttestRequest {
    pub candidate_id: String,
    pub evidence_hash: String,   // SHA-256 hex of serialised EvidenceRecord vec
    pub proposer_peer_id: String,
    pub deadline_secs: u64,
}

pub struct AttestResponse {
    pub candidate_id: String,
    pub peer_id: String,
    pub verdict: AttestVerdict,
    pub evidence_id: String,
    pub signature_hex: String,   // ed25519 over (candidate_id|verdict|evidence_id)
}

pub enum AttestVerdict { Accept, Reject, Abstain }

pub struct ContradictRequest {
    pub candidate_id: String,
    pub contradicting_evidence: serde_json::Value,  // serialised EvidenceRecord
    pub reason: String,
    pub validator_peer_id: String,
    pub signature_hex: String,
}

pub struct ContradictAck {
    pub candidate_id: String,
    pub accepted: bool,
    pub reason: String,
}
```

`QuorumAttestationCollector`:

```rust
pub struct QuorumConfig {
    pub min_peers: u32,          // default 2
    pub quorum_fraction: f64,    // default 0.67
    pub timeout_secs: u64,       // default 30
}

pub struct QuorumAttestationCollector {
    candidate_id: String,
    config: QuorumConfig,
    responses: Vec<AttestResponse>,
    deadline: std::time::Instant,
}

pub enum QuorumVerdict { Accept, Reject, NoQuorum, Pending }

impl QuorumAttestationCollector {
    pub fn new(candidate_id: String, config: QuorumConfig) -> Self;
    pub fn collect(&mut self, response: AttestResponse) -> Result<(), AttestError>;
    pub fn verdict(&self) -> QuorumVerdict;
    pub fn is_expired(&self) -> bool;
}
```

**Degradation:** `QuorumConfig { min_peers: 1, .. }` degenerates to current single-node behaviour. Default config is `min_peers: 1` so existing code is unaffected.

New `AuditKind::AttestContradicted` added to `urace-audit-types`.

---

## Definition of Done

1. `check_intent_mismatch` reads `state/intent_acknowledged`; `set-intent --acknowledge` resumes planning.
2. `e2e_goal_seeds_task_and_acceptance_advances_state` passes: seq advances to 1 from a cold `LoopContext`.
3. `AttestRequest`, `AttestResponse`, `AttestVerdict`, `ContradictRequest`, `ContradictAck` are defined, serialisable, and tested.
4. `QuorumAttestationCollector` correctly gates on `min_peers` and `quorum_fraction`; single-peer mode (min_peers=1) passes with one Accept.
5. `AuditKind::AttestContradicted` added.
6. All existing tests pass; `cargo build` clean.
