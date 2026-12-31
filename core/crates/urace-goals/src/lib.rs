//! `urace-goals` — goal lifecycle, auto-goals, analytics, and telemetry.
//!
//! # Key invariant
//! `GoalStore::complete` only sets `mint_entitlement = Some(…)` when `score_delta > 0`.
//! Zero or negative deltas never trigger minting (§CLAUDE.md token economics).

pub mod accepted_state_feedback;
pub mod analytics;
pub mod auto_goals;
pub mod claude_intent_parser;
pub mod cost_pacer;
pub mod decision_feedback;
pub mod drift_detector;
pub mod external_metrics;
pub mod failure_detector;
pub mod goal;
pub mod goal_learner;
pub mod goal_selector;
pub mod inspection;
pub mod intent_parser;
pub mod outcome_miner;
#[cfg(test)]
mod pipeline_tests;
pub mod plan_context;
pub mod planner_model;
pub mod product_goal;
pub mod product_state_inspector;
pub mod session_context;
pub mod signal_ingester;
pub mod telemetry;
pub mod template_store;
pub mod text_extractor;
pub mod value_discovery;
pub mod value_trajectory;
pub mod work_prioritizer;

pub use accepted_state_feedback::AcceptedStateFeedback;
pub use analytics::{AnalyticsError, Metric, MetricStore};
pub use auto_goals::{AutoGoalEngine, GoalTemplate};
pub use claude_intent_parser::ClaudeIntentParser;
pub use cost_pacer::{CostPacer, DEFAULT_ALPHA, DEFAULT_MAX_RATIO_UCR_PER_DELTA};
pub use drift_detector::{
    detect_drift, detect_drift_bonded, BondedBlockReason, BondedDriftReport, BondedDriftVerdict,
    DriftConfig, DriftError, DriftReport, DriftVerdict, RealizedScope, MAX_CAPABILITY_LEN,
    MAX_REALIZED_CAPABILITIES, REALIZED_SCOPE_VERSION, SCOPE_AXIS_COUNT,
};
pub use external_metrics::{
    collect, export_metrics_sink, score_delta_from_external, CollectResult, ExportResult,
    ExternalEvent, ExternalMetricsError, Observation, SourceError,
};
pub use failure_detector::{FailurePatternDetector, DEFAULT_THRESHOLD};
pub use goal::{current_unix_secs, Goal, GoalError, GoalStatus, GoalStore, MintSignal};
pub use goal_learner::GoalLearner;
pub use goal_selector::{DefaultGoalSelector, GoalSelector, SelectedGoal};
pub use inspection::{vitals_snapshot, vitals_snapshot_full, VitalsSnapshot};
pub use intent_parser::{IntentParser, ParsedIntent, SubtaskSpec};
pub use outcome_miner::{GoalSuggestion, OutcomeMiner};
pub use plan_context::{
    AuditMode, IntentAnchor, IntentAnchorBuilder, PlanContext, PlanContextBuilder,
    PlanContextError, QualityFloor, ScopeDimension, MAX_CAPABILITIES_PER_ANCHOR, MAX_SCOPE_DELTA,
    MIN_SIGNER_THRESHOLD, PLAN_CONTEXT_VERSION, QUALITY_FLOOR_MAX_BPS,
};
pub use planner_model::{PlannerModel, PlannerModelError, TaskTypeStats, PCS_WINDOW};
pub use product_goal::{GoalDirection, ProductDeltaRecord, ProductGoal, ProductGoalError};
pub use product_state_inspector::{ProductStateInspector, ProductStateSnapshot};
pub use session_context::SessionContext;
pub use signal_ingester::{ProductSignal, SignalIngester};
pub use telemetry::{TelemetryEmitter, TelemetryError, TelemetryEvent, BUFFER_LIMIT};
pub use template_store::{OperatorTemplate, TemplateStore};
pub use value_discovery::{
    discover_signals, rank_signals, top_signals, value_digest, ValueDiscovery, ValueSignal,
};
pub use value_trajectory::{
    compute_acceleration, compute_trajectory, render_trajectory, self_correction_needed, trend,
    AccelerationDirection, AccelerationReport, TrajectoryPoint, ValueTrajectory,
    MIN_CHECKPOINTS_FOR_ACCELERATION,
};
pub use work_prioritizer::{ActiveGoal, GoalAlignment, WorkPrioritizer, WorkPriorityScore};
