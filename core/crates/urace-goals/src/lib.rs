//! `urace-goals` — goal lifecycle, auto-goals, analytics, and telemetry.
//!
//! # Key invariant
//! `GoalStore::complete` only sets `mint_entitlement = Some(…)` when `score_delta > 0`.
//! Zero or negative deltas never trigger minting (§CLAUDE.md token economics).

pub mod text_extractor;
pub mod analytics;
pub mod session_context;
#[cfg(test)] mod pipeline_tests;
pub mod product_state_inspector;
pub mod signal_ingester;
pub mod accepted_state_feedback;
pub mod cost_pacer;
pub mod auto_goals;
pub mod intent_parser;
pub mod claude_intent_parser;
pub mod outcome_miner;
pub mod failure_detector;
pub mod goal_learner;
pub mod template_store;
pub mod decision_feedback;
pub mod external_metrics;
pub mod goal;
pub mod goal_selector;
pub mod planner_model;
pub mod product_goal;
pub mod telemetry;
pub mod work_prioritizer;

pub use analytics::{AnalyticsError, Metric, MetricStore};
pub use auto_goals::{AutoGoalEngine, GoalTemplate};
pub use external_metrics::{
    collect, export_metrics_sink, score_delta_from_external, CollectResult, ExportResult,
    ExternalEvent, ExternalMetricsError, Observation, SourceError,
};
pub use goal::{current_unix_secs, Goal, GoalError, GoalStatus, GoalStore, MintSignal};
pub use goal_selector::{DefaultGoalSelector, GoalSelector, SelectedGoal};
pub use planner_model::{PlannerModel, PlannerModelError, TaskTypeStats, PCS_WINDOW};
pub use product_goal::{GoalDirection, ProductDeltaRecord, ProductGoal, ProductGoalError};
pub use telemetry::{TelemetryEmitter, TelemetryError, TelemetryEvent, BUFFER_LIMIT};
pub use work_prioritizer::{ActiveGoal, GoalAlignment, WorkPrioritizer, WorkPriorityScore};
pub use template_store::{OperatorTemplate, TemplateStore};
pub use cost_pacer::{CostPacer, DEFAULT_ALPHA, DEFAULT_MAX_RATIO_UCR_PER_DELTA};
pub use intent_parser::{IntentParser, ParsedIntent, SubtaskSpec};
pub use claude_intent_parser::ClaudeIntentParser;
pub use outcome_miner::{GoalSuggestion, OutcomeMiner};
pub use failure_detector::{FailurePatternDetector, DEFAULT_THRESHOLD};
pub use goal_learner::GoalLearner;
pub use product_state_inspector::{ProductStateInspector, ProductStateSnapshot};
pub use signal_ingester::{ProductSignal, SignalIngester};
pub use accepted_state_feedback::AcceptedStateFeedback;
pub use session_context::SessionContext;
