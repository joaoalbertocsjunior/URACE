# urace-intake

## Role
Phase 0d freeform-prompt intake pipeline. Converts natural-language prompts into authority-gated, deterministic Intents routed through `urace-authority::resolve_with_config`.

## Entry points
- src/lib.rs — module surface and public re-exports
- src/verb_catalog.rs — frozen v1 verb catalog (59 ops) + governance-gated `ExtensionRegistry`
- src/goal_spec.rs — `GoalSpec` schema + strict `validate()` fail-closed validator
- src/quorum.rs — two-model quorum + `DivergenceReport` for disambiguation routing
- src/quality.rs — deterministic `QualityScorer` + `DryRunGate` + `check_preconditions`
- src/splitter.rs — `split_prompt` + `FragmentParser` trait; detects scope-straddle and conflicting writes
- src/composition_guard.rs — `capability_closure` + `enforce()`; mirrors `urace-exchange::composition` pre-dispatch
- src/scope.rs — `SCOPE_CATALOG` + `check_verb_in_scope` / `check_plan_scopes` fail-closed scope-to-crate binding
- src/intent_ledger.rs — `IntentLedger` append-only HMAC-chained store; `(epoch, nonce)` dedup window + replay verifier
- src/economic_gate.rs — `compute_parse_cost` + `CollateralBucket` anti-DoS (saturating, charge/lock/release/slash/refill)
- src/constraint_sat.rs — plan-level constraints (double-write, mint/burn, irreversible cap) + `IntentDag` cycle/depth/edge caps
- src/baseline.rs — `BaselineChecker` pins catalog_hash + goal_spec_version + TTL window (hard cap `MAX_TTL_EPOCHS=10`)
- src/intent_scheduler.rs — deterministic wave packer; `(Shared, Exclusive)` locks per resource; `default_locks_for` derives from VerbClass
- src/cost_scheduler.rs — Phase 8a/8b: `schedule_with_budget` adds cost + priority on top of the wave packer; `dry_run_plan` returns `BudgetReport { headroom_units, over_budget }` with zero side effects
- src/dry_plan.rs — `DryPlanGate` composes per-intent dry-runs; aggregated `DryPlanReport` with cost + class counts + side-effect union
- src/rollback.rs — `build_rollback_plan` reverse-order inverses for `WriteReversible`; irreversibles fail-closed into governance compensation
- src/context_assembler.rs — `ContextAssembler` filters doc fragments by `DelegationSet`; byte-budget greedy pack; deterministic
- src/determinism.rs — `DeterminismPolicy` (temp=0,top_p=0,seed) + `ParseCache` + `check_reparse_drift` fail-closed detector
- src/audit_journal.rs — `AuditJournal` HMAC-chained pipeline-event log (prompt/parse/dispatch/commit/rollback); byte-identical replay
- src/metrics.rs — `MetricsSink` trait + `InMemoryMetrics` reference sink + `DriftDetector` per-epoch rate-shift alerter
- src/disambiguation.rs — `DisambiguationQueue` structured human-in-the-loop; Chosen/RejectAll/EditedIntent outcomes; expiry fail-closed
- src/paraphrase_fuzzer.rs — deterministic splitmix64 adversarial paraphraser; 6 strategies; `detect_fragility` flags parsers whose canonical bytes drift across variants
- src/conformance.rs — TLA+-style `ModelState`/`ModelAction`/`step`; property fuzz `run_property_fuzz`; enforces fail-closed + dedup + ttl-monotone + terminal-closure
- src/reject_policy.rs — `RejectPolicyGate` Ed25519-quorum allow-list over `GovernedRejectVariant`; default empty → every reject escalates until governance explicitly admits it
- tests/soak_stacked_attacks.rs — 9 end-to-end soak scenarios stacking paraphrase fuzz × dedup × divergent quorum × collateral drain × reject-policy escalation × conformance invariants × ledger chain parity

## Local commands
cd core && cargo build -p urace-intake -j1
cd core && cargo test --lib -p urace-intake -j1

## Owned invariants
- Verb catalog v1 is frozen at compile time — reordering `CATALOG_V1` is a protocol break; the Sha256 digest in `catalog_v1_hash()` pins the ordering.
- Extensions are governance-gated: `ExtensionRegistry::register` requires an Ed25519 quorum over the deterministic `proposal_hash()`; fail-closed on missing / invalid / unknown-signer signatures.
- `VerbId::Extension(_)` ids are append-only — accepted extensions never leave the registry.
- `blocked_from_freeform` verbs (e.g. `on_breaker_trip`, `activate_upgrade`, `slash_cartel_cluster`) must never be callable through the freeform pipeline; framework call-sites only.
- Every write-class verb (`WriteReversible` / `WriteIrreversible`) carries `requires_confirm = true`.
- `GoalSpec` is `deny_unknown_fields` — unknown JSON keys reject at parse; `validate` rechecks `catalog_hash`, verb class, confirm-token presence, scope/title/args/nonce bounds.

## Pitfalls
- Adding a new post-v1 verb goes through `ExtensionRegistry`, not by editing `CATALOG_V1`.
- `symbol` strings in extension proposals must not collide with any v1 catalog symbol — the registry rejects duplicates up front.
- `ExtensionProposal::proposal_hash` must stay signature-independent, otherwise re-signing a rejected proposal would mint a new hash and break idempotency.
- `GoalSpec::catalog_hash` is a hex string of the runtime catalog digest; a mismatch is fail-closed, not a warning — downgrade reroutes through governance.
