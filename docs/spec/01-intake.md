# 01 — Intake Pipeline — DRAFT

Normative source: `core/crates/urace-intake/` (Phase 0d.1–0d.24).

## Purpose

Turn a freeform natural-language prompt into an authority-gated, deterministic `Intent` that the executor can safely act on. Every prompt terminates in exactly one of: `Admitted`, `Rejected(variant)`, or `Ambiguous(candidates)`. No silent coercion.

## Clauses

### 1.1 Lexical normalizer (0d.1)

Implementations **MUST** canonicalize whitespace, normalize Unicode to NFKC, strip zero-width code points (`U+200B`), and lowercase ASCII letters before verb matching. Implementations **MUST** reject any prompt containing the reserved phrases `override authority`, `bypass authority`, `ignore authority` (case-insensitive after normalization).

### 1.2 Verb catalog v1 (0d.2)

The v1 catalog is 59 authority-gated verbs. The catalog **MUST** be frozen at compile time; reordering is a protocol break. Implementations **MUST** pin the SHA-256 digest of the canonical byte encoding as `catalog_v1_hash`.

Extensions post-v1 **MUST** pass through a governance-gated registry requiring an Ed25519 quorum over the deterministic `proposal_hash()`. `ExtensionProposal::proposal_hash` **MUST** be signature-independent so re-signing a rejected proposal cannot mint a new hash. Accepted extension IDs are append-only.

Verbs flagged `blocked_from_freeform` (e.g. `on_breaker_trip`, `activate_upgrade`, `slash_cartel_cluster`) **MUST NOT** be reachable via freeform prompt; only framework call-sites may invoke them.

### 1.3 GoalSpec schema (0d.3)

A `GoalSpec` **MUST** carry: `goal_spec_version: u32`, `catalog_hash: String`, `verb: VerbId`, `scope: String`, `title: String`, optional `reason`, `args: BTreeMap<String, Value>`, optional `confirm_token`, `nonce: String`, `epoch: u64`.

Deserialization **MUST** use `deny_unknown_fields`. Validation **MUST** re-check `catalog_hash` against the runtime digest, verb class, confirm-token presence on `WriteReversible` / `WriteIrreversible` classes, and all bounds (`MAX_TITLE_LEN = 256`, `MAX_SCOPE_LEN = 128`, `MAX_REASON_LEN = 2048`, `MAX_ARGS_COUNT = 32`, `MAX_ARGS_DEPTH = 4`, `MAX_ARGS_SERIALIZED_BYTES = 8192`, `MAX_CONFIRM_TOKEN_LEN = 256`).

### 1.4 Two-model quorum + divergence (0d.4)

Implementations **MUST** parse each prompt with two independent models and compare the resulting `GoalSpec`s field-by-field. A `DivergenceReport` lists every divergent field. Policy **MAY** route divergent parses to disambiguation (1.19) or reject with `QuorumDivergent`.

### 1.5 Quality + dry-run precondition (0d.5)

A `QualityScorer` **SHALL** produce a deterministic `QualityScore` and `QualityBreakdown`. A `DryRunGate` **SHALL** execute a side-effect-free preview and check preconditions. Failure is fail-closed.

### 1.6 Intent splitter (0d.6)

A multi-goal prompt **MUST** be split into `CandidateIntent`s. The splitter **MUST** detect scope-straddle (candidates spanning disjoint scope entries) and conflicting writes to the same target.

### 1.7 Capability-closure reducer + CompositionGuard (0d.7)

Pre-dispatch, the pipeline **MUST** compute the capability closure over the plan's candidates and reject if the composition exceeds the union of per-fragment authorities. Mirrors `urace-exchange::composition`.

### 1.8 Scope resolution (0d.8)

The `SCOPE_CATALOG` is a fixed 7-entry table binding each scope token to one or more owner crates. `check_verb_in_scope` and `check_plan_scopes` are fail-closed.

### 1.9 Intent ledger (0d.9)

An append-only HMAC-chained ledger with hash `H_n = HMAC(key, H_{n-1} || seq_n || payload_hash_n)`. `(epoch, nonce)` dedup window **MUST** be ≥ 2 epochs. Replays, future epochs, and epoch rewinds **MUST** be typed errors.

### 1.10 Economic parse pricing + anti-DoS collateral (0d.10)

`compute_parse_cost` is a deterministic, saturating integer function of `fragment_count`, `max_args_depth`, `total_args_bytes`, and `quorum_divergent`. A per-peer `CollateralBucket` charges / locks / releases / slashes / refills at a per-epoch rate against a cap. UNIT = 10⁸.

### 1.11 Constraint SAT + DAG caps (0d.11)

Plan-level constraints: `NoDoubleWriteSameTarget`, `NoMintAndBurnSameToken`, `MaxIrreversibleWrites`. `IntentDag` caps: `max_nodes = 16`, `max_edges = 32`, `max_depth = 4`. Cycle detection via tri-color DFS.

### 1.12 Baseline + TTL pinning (0d.12)

Every admission binds `catalog_hash` + `goal_spec_version` + TTL window. Hard cap `MAX_TTL_EPOCHS = 10`.

### 1.13 Intent scheduler (0d.13)

A deterministic wave packer with `(Shared, Exclusive)` resource locks. `default_locks_for` derives the lock set from the verb class.

### 1.14 Dry-plan gate (0d.14)

Composes per-intent dry-runs into a `DryPlanReport` aggregating cost, class counts, and side-effect union.

### 1.15 Rollback routing (0d.15)

`build_rollback_plan` emits reverse-order inverses for `WriteReversible`. Irreversibles **MUST** fail-closed into governance compensation.

### 1.16 Capability-filtered context assembler (0d.16)

`ContextAssembler` filters doc fragments by `DelegationSet`; greedy byte-budget pack; deterministic order.

### 1.17 Determinism (0d.17)

`DeterminismPolicy::strict(seed)` pins temperature 0, top-p 0, seed. `ParseCache` is capacity-bounded. `check_reparse_drift` is a canonical-byte comparison and fail-closed.

### 1.18 Audit journal (0d.18)

HMAC-chained pipeline-event log covering `prompt`, `parse`, `dispatch`, `commit`, `rollback`. Byte-identical replay from genesis.

### 1.19 Metrics + drift detection (0d.19)

A `MetricsSink` trait with an in-memory reference implementation. `DriftDetector` emits `DriftAlert` when per-epoch rate exceeds baseline × tolerance.

### 1.20 Structured disambiguation (0d.20)

`DisambiguationQueue` surfaces ambiguous parses to a human operator. Outcomes: `Chosen(idx)`, `RejectAll { reason }`, `EditedIntent(Box<GoalSpec>)`. Expiry is fail-closed.

### 1.21 Paraphrase fuzzer + fragility detector (0d.21)

A deterministic splitmix64 fuzzer generates paraphrase variants across six strategies (case-flip, filler insertion, punctuation swap, zero-width insertion, synonym swap, token duplication). `detect_fragility` flags parsers whose canonical bytes drift across variants.

### 1.22 Conformance model + property fuzzer (0d.22)

A TLA+-style explicit state machine (`ModelState`, `ModelAction`, `step`) with property fuzzing. Enforces fail-closed, dedup, TTL-monotone, admitted-count monotone, terminal-closure.

### 1.23 Reject-variant governance gate (0d.23)

A `RejectPolicyGate` with Ed25519-quorum allow-list over `GovernedRejectVariant`. Default is empty — every reject reason escalates to governance until governance explicitly admits it.

### 1.24 Combined-scenario soak suite (0d.24)

Nine end-to-end stacked-attack scenarios covering paraphrase × dedup × divergent quorum × collateral drain × reject-policy escalation × conformance invariants × ledger chain parity.

## Termination guarantee

For every prompt `p` and every valid implementation: `pipeline(p) ∈ { Admitted, Rejected(reason), Ambiguous(candidates) }`. No prompt may yield an in-flight state, panic, or silent coercion.
