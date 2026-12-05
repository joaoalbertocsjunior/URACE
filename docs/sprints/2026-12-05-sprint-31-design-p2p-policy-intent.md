# URACE Sprint 31 — Design Sprint: P2P, Policy, Intent

**Sprint start:** 2026-12-05
**Objective:** No code ships. Produce five written designs precise enough that Sprint 32+ can begin implementation without further design work.

---

## Design 1: Multi-Peer Attestation Protocol

**Problem:** The quality gate today accepts evidence from one node. A single node can manufacture passing evidence. Multi-peer attestation requires a quorum of independent nodes to agree before accepted state advances.

**Protocol:**

```
Proposer                    Validators (N peers)
   │
   │── AttestRequest ──────► each validator
   │   {candidate_id,            │
   │    evidence_hash,           │ verify independently
   │    deadline_secs}           │
   │                             │
   │◄── AttestResponse ─────────┘
   │   {peer_id, verdict: Accept|Reject|Abstain,
   │    evidence_id, signature}
   │
   │ collect until quorum OR deadline
   │
   │── advance accepted state (quorum met)
   │   OR fail with NoQuorum (< min_peers responded Accept)
```

**Parameters:**
- `min_attestation_peers: u32` — minimum Accept responses required (default 2)
- `attestation_timeout_secs: u64` — deadline from request to verdict collection (default 30)
- `quorum_fraction: f64` — fraction of responding peers that must Accept (default 0.67)

**Wire types (new in `urace-p2p`):**
```rust
struct AttestRequest {
    candidate_id: String,
    evidence_hash: String,   // SHA-256 of serialised EvidenceRecord
    proposer_peer_id: String,
    deadline_secs: u64,
}

struct AttestResponse {
    candidate_id: String,
    peer_id: String,
    verdict: AttestVerdict,  // Accept | Reject | Abstain
    evidence_id: String,
    signature_hex: String,   // ed25519 over (candidate_id|verdict|evidence_id)
}

enum AttestVerdict { Accept, Reject, Abstain }
```

**Integration point:** `attempt_single_node_acceptance` in `runtime_loop.rs` becomes `attempt_quorum_acceptance`. It fires `AttestRequest` to all known peers, waits up to `attestation_timeout_secs`, then proceeds iff `Accept_count / responding_count >= quorum_fraction && Accept_count >= min_attestation_peers`.

**Fallback:** When `min_attestation_peers == 1` (default single-node mode), the protocol degenerates to current behaviour — no network calls needed.

---

## Design 2: IndependentValidator Wire Protocol

**Problem:** A second peer must be able to submit contradicting evidence that overrides or invalidates a pending acceptance. Currently evidence is proposer-only.

**Protocol:**

```
Validator                   Proposer
   │
   │── ContradictRequest ──► proposer
   │   {candidate_id,              │
   │    contradicting_evidence,    │ verify claim
   │    reason,                    │ if valid: reject candidate
   │    signature}                 │   emit AuditKind::AttestContradicted
   │                               │ if invalid: log and ignore
   │◄── ContradictAck ─────────────┘
   │   {accepted: bool, reason}
```

**Wire types:**
```rust
struct ContradictRequest {
    candidate_id: String,
    contradicting_evidence: EvidenceRecord,
    reason: String,
    validator_peer_id: String,
    signature_hex: String,  // over (candidate_id|evidence_id|reason)
}

struct ContradictAck {
    candidate_id: String,
    accepted: bool,
    reason: String,
}
```

**Validity rules for a ContradictRequest:**
1. Signature must verify against `validator_peer_id`'s registered public key.
2. `contradicting_evidence.source_type` must not be `ExecutorClaim`.
3. The candidate must still be in `pending_candidates` (not yet accepted).

**Integration point:** New handler in `runtime_loop.rs` `run_one_cycle` — before `dispatch_work`, process any pending `ContradictRequest` messages. Valid contradictions call `goal_store.reject(goal_id)` and append `AuditKind::AttestContradicted`.

**New AuditKind:** `AttestContradicted { candidate_id, validator_peer_id, reason }`.

---

## Design 3: Cedar/OPA Minimum Viable Policy Corpus

**Problem:** `resolve_with_config` uses internal Rust authority logic. Policy changes require recompilation. Cedar/OPA would allow operator-defined policy without code changes.

**Minimum viable corpus — Cedar:**

```cedar
// Allow full autonomy for local implementation changes
permit(
  principal == Role::"executor",
  action == Action::"dispatch",
  resource in Scope::"implementation"
) when {
  context.autonomy_level == "Full" &&
  !context.is_financial_scope
};

// Financial scopes always require explicit delegation
forbid(
  principal,
  action == Action::"dispatch",
  resource in Scope::"financial"
) unless {
  context has financial_operations_delegation &&
  context.financial_operations_delegation == true
};

// Settlement requires financial_operations even under Full autonomy
forbid(
  principal,
  action == Action::"dispatch",
  resource == Scope::"settlement"
) unless {
  context has financial_operations_delegation
};
```

**Integration point:** `resolve_with_config` in `urace-authority` gains a secondary evaluation path:
```rust
fn resolve_with_config(obj, config, policy, eligible, budget) -> Resolution {
    // 1. Existing Rust logic (always runs — provides baseline)
    let rust_outcome = existing_resolve(obj, config, policy, eligible, budget);
    
    // 2. If Cedar policy file exists at state/policy.cedar: evaluate it
    //    If Cedar DENIES and Rust ALLOWS: use DENIED (Cedar is additive-restrictive)
    //    If Cedar ALLOWS and Rust DENIES: use DENIED (Rust is never bypassed)
    //    Both must allow for AutonomouslyAuthorized to pass
}
```

**Call site additions:** No new call sites — the existing call sites in `runtime_loop.rs` automatically get Cedar evaluation once it's in `resolve_with_config`.

**Policy file:** `state/policy.cedar` — operator-editable, never auto-generated. Governance token required to modify (treat `policy` as a protected path in `GovernanceGuard`).

**Stub path:** When Cedar is not compiled in (`cedar` feature flag off) or policy file absent: skip Cedar evaluation entirely and return Rust outcome. No change to existing behaviour.

---

## Design 4: Collateral Enforcement by Default

**Problem:** `check_and_record_collateral` and `KademliaTable::with_min_collateral` exist but are not enforced at admission. A peer without collateral can join, bid on tasks, and earn UCR.

**Design:**

Collateral enforcement must be a hard gate at two points:

**Gate A — P2P admission (`sybil_gate.rs`):**
```rust
// Current: check_and_record_collateral is called but non-fatal
// New: return Err(SybilGateError::InsufficientCollateral) if below threshold
pub fn admit_peer(peer_id: &str, collateral_ucr: u64) -> Result<(), SybilGateError> {
    if collateral_ucr < MIN_COLLATERAL_UCR {
        return Err(SybilGateError::InsufficientCollateral {
            peer_id: peer_id.to_string(),
            required: MIN_COLLATERAL_UCR,
            provided: collateral_ucr,
        });
    }
    check_and_record_collateral(peer_id, collateral_ucr)
}
```

**Gate B — Task bid acceptance (`peer_task_router.rs`):**
Before accepting a bid, verify the peer's collateral record exists and is current.

**In-memory stub path (for single-node / test mode):**
```rust
pub struct CollateralStore {
    inner: Arc<Mutex<HashMap<String, u64>>>,
    mode: CollateralMode,
}

pub enum CollateralMode {
    Enforced { min_ucr: u64 },
    Stub,  // single-node: all peers treated as having infinite collateral
}
```

`CollateralMode::Stub` is the current behaviour. `CollateralMode::Enforced` is the production target. The switch is controlled by `network.collateral_enforcement: bool` in `RuntimeConfig`.

**DHT interface (minimum):**
```rust
pub trait CollateralRegistry: Send + Sync {
    fn record(&self, peer_id: &str, amount_ucr: u64) -> Result<(), CollateralError>;
    fn lookup(&self, peer_id: &str) -> Option<u64>;
    fn withdraw(&self, peer_id: &str, amount_ucr: u64) -> Result<(), CollateralError>;
}
```

Local `InMemoryCollateralRegistry` implements this trait for single-node mode. A future `DHTCollateralRegistry` implements it for multi-node.

---

## Design 5: Intent Corpus

**Problem:** `ClaudeAutoPlanner` and `AnyPlanner` output is unconstrained. The LLM can generate any task. §62z fires at execution, not at planning. There is no operator-defined intent document the planner must respect.

**Design:**

**Intent document — `state/intent.json`:**
```json
{
  "revision": "v1",
  "allowed_scopes": ["implementation", "sources", "work_market"],
  "forbidden_scopes": ["settlement", "financial"],
  "allowed_goal_prefixes": ["Improve", "Reduce", "Resolve", "Configure", "Add"],
  "forbidden_keywords": ["transfer", "withdraw", "send payment", "override authority"],
  "max_concurrent_ai_goals": 5,
  "require_human_approval_for_new_scope": true
}
```

**Planner constraint:** `ClaudeAutoPlanner::call_claude_api` prepends the intent document to the system prompt:
```
You must only generate tasks that fall within the following operator-defined intent:
<intent>{intent_json}</intent>
Tasks outside this intent must not be generated.
```

**Task-level authority gate (pre-post validation):**
Before `ctx.work_market.post_task(task, true)` in `run_auto_plan`:
```rust
fn validate_task_against_intent(task: &WorkTask, intent: &IntentCorpus) -> Result<(), IntentViolation> {
    // 1. Scope must be in allowed_scopes
    // 2. No forbidden_keywords in task title
    // 3. Task count for scope must be < max_concurrent_ai_goals
    // 4. If new scope not in allowed_scopes: IntentViolation::NewScopeRequiresApproval
}
```

Tasks that fail validation are rejected before posting and appended to `state/intent_violations.jsonl`.

**Intent revision binding:**
`AcceptedProductState.active_intent_revision` becomes the SHA-256 hash of the current `state/intent.json` content (not a free string). Mismatch between stored revision and actual file hash → planning is suspended until operator acknowledges with `urace governance set-intent --acknowledge`.

**Cache invalidation:**
`ResultCache` stores a `intent_revision` alongside each cached plan. On cache lookup, if stored revision ≠ current intent hash → cache miss forced.

**Audit trail:**
New `AuditKind::PlannerTaskProposed { task_id, scope, source: "claude"|"codex"|"rule" }` — appended before every `post_task` from the planner, whether accepted or rejected.

**New CLI action:** `urace governance set-intent --file <path>` — atomically writes `state/intent.json`, recomputes revision hash, and invalidates the plan cache.

---

## Definition of Done (Sprint 31)

All five designs above are written with enough precision that:
1. Wire types are fully specified (no ambiguous fields)
2. Integration points name the exact function/file/line pattern
3. The stub/fallback path for single-node mode is defined for each design
4. No design decision is left open — if a tradeoff was made, it is recorded here

Sprint 32 implements Design 5 (intent corpus) — the highest-priority gap.
Sprints 33–34 implement Designs 1–4 (P2P attestation, IndependentValidator, Cedar/OPA, collateral).
