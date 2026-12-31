//! Phase 0d — Freeform-prompt intake pipeline.
//!
//! The intake crate turns a freeform natural-language prompt into a validated,
//! authority-gated, deterministic Intent that the executor can safely act on.
//!
//! Modules (landed in Phase 0d sub-phases 0d.1–0d.24):
//! * [`verb_catalog`] — frozen v1 catalog of 59 authority-gated verbs plus a
//!   governance-gated extension registry (0d.2).

pub mod audit_journal;
pub mod baseline;
pub mod composition_guard;
pub mod conformance;
pub mod constraint_sat;
pub mod context_assembler;
pub mod cost_scheduler;
pub mod credential_intake;
pub mod determinism;
pub mod disambiguation;
pub mod dry_plan;
pub mod economic_gate;
pub mod goal_spec;
pub mod intent_ledger;
pub mod intent_scheduler;
pub mod metrics;
pub mod paraphrase_fuzzer;
pub mod quality;
pub mod quorum;
pub mod reject_policy;
pub mod rollback;
pub mod scope;
pub mod splitter;
pub mod verb_catalog;

pub use composition_guard::{
    capability_closure, enforce as enforce_composition, CapabilitySet, CompositionError,
    DelegationSet,
};
pub use splitter::{
    split_prompt, CandidateIntent, DeclarativeFragmentParser, FragmentParser, SplitError,
    SplitPlan,
};

pub use goal_spec::{
    parse as parse_goal_spec, serialize as serialize_goal_spec, validate as validate_goal_spec,
    GoalSpec, GoalSpecError, GOAL_SPEC_VERSION,
};
pub use audit_journal::{AuditJournal, IntakeEvent, JournalEntry, JournalError};
pub use credential_intake::{
    redact_and_ingest, IntakeRedaction, IntakeRedactionError, REDACTION_TAG_PREFIX,
    REDACTION_TAG_SUFFIX,
};
pub use conformance::{
    run_property_fuzz, step as conformance_step, ConformanceError, ModelAction, ModelState,
    PipelineOutcome, RejectReason,
};
pub use baseline::{Baseline, BaselineChecker, BaselineError, MAX_TTL_EPOCHS};
pub use constraint_sat::{
    evaluate as evaluate_constraints, validate_dag, Constraint, ConstraintError, DagCaps, DagError,
    IntentDag, MaxIrreversibleWrites, NoDoubleWriteSameTarget, NoMintAndBurnSameToken,
};
pub use context_assembler::{
    AssembledContext, ContextAssembler, ContextError, ContextFragment,
};
pub use determinism::{
    cache_key as parse_cache_key, check_reparse_drift, require_strict as require_strict_policy,
    DeterminismError, DeterminismPolicy, ParseCache,
};
pub use disambiguation::{
    AmbiguityReason, DisambiguationError, DisambiguationOutcome, DisambiguationQueue,
    DisambiguationRequest,
};
pub use dry_plan::{DryPlanError, DryPlanGate, DryPlanReport};
pub use economic_gate::{
    compute_parse_cost, CollateralBucket, EconomicGateError, ParseCostConfig, ParsePriceInput,
    UNIT,
};
pub use intent_ledger::{
    AdmittedIntent, IntentLedger, IntentLedgerError, CHAIN_KEY_LEN, DEFAULT_DEDUP_WINDOW,
    GENESIS_HEAD,
};
pub use intent_scheduler::{
    default_locks_for, schedule as schedule_intents, LockMode, ResourceLock, Schedule,
    SchedulerError,
};
pub use cost_scheduler::{
    dry_run_plan, schedule_with_budget, BudgetEnvelope, BudgetReport, CostAwareSchedule,
    CostSchedulerError, CostWeight, WaveCost,
};
pub use metrics::{
    DriftAlert, DriftDetector, InMemoryMetrics, Metric, MetricsSink, ParseRejectReason,
};
pub use paraphrase_fuzzer::{
    detect_fragility, paraphrase, FragilityError, FragilityReport, ParaphraseConfig,
    ParaphraseParser, ParaphraseStrategy, ALL_STRATEGIES,
};
pub use reject_policy::{
    GovernedRejectVariant, RejectPolicy, RejectPolicyError, RejectPolicyGate, RejectPolicyUpdate,
    RejectRouting,
};
pub use quality::{
    check_preconditions, DeterministicDryRunGate, DryRunError, DryRunGate, DryRunReport,
    HeuristicQualityScorer, PreconditionConfig, PreconditionError, QualityBreakdown,
    QualityScore, QualityScorer,
};
pub use quorum::{
    evaluate_quorum, DivergenceField, DivergenceReport, ModelCandidate, QuorumConfig,
    QuorumOutcome,
};
pub use rollback::{
    build_rollback_plan, preview_rollback, RollbackError, RollbackPlan,
};
pub use scope::{
    check_plan_scopes, check_verb_in_scope, known_scopes, scope_entry, ScopeEntry, ScopeError,
    SCOPE_CATALOG,
};
pub use verb_catalog::{
    catalog_v1_hash, spec, ExtensionError, ExtensionProposal, ExtensionRegistry,
    GovernanceSigner, ScopeGate, VerbClass, VerbId, VerbSpec, VerbSpecOwned,
    CATALOG_V1,
};
