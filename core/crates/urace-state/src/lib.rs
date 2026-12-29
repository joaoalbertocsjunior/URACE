//! urace-state — runtime state management for URACE nodes.
//!
//! Covers: scope priority queues, asset registry, reputation categories,
//! resource usage tracking, workflow state machines, decision records,
//! bounded inbox, node self-metrics, and accepted product state.

pub mod accepted_state;
pub mod accepted_state_store;
pub mod append_store;
pub mod asset_registry;
pub mod decision_record;
pub mod feature_index;
pub mod inbox;
pub mod reputation_categories;
pub mod resource_usage;
pub mod scope_priority;
pub mod self_metrics;
pub mod workflow_state;

pub use asset_registry::{Asset, AssetError, AssetRegistry};
pub use decision_record::{DecisionRecord, DecisionStore, ProvenanceStatus};
pub use inbox::{
    Inbox, InboxError, InboxRateGuard, InboxRateResult, Message, INBOX_MICRO_BURN_UCR,
    INBOX_RATE_LIMIT_PER_MIN,
};
pub use reputation_categories::{
    ConsensusProfile, PeerReputation, ReputationCategories, ReputationStore,
};
pub use resource_usage::{ResourceUsage, UsageTracker};
pub use scope_priority::{PriorityQueue, ScopeScore};
pub use self_metrics::{MetricEntry, MetricsCollector, NodeMetrics};
pub use workflow_state::{WorkflowError, WorkflowState, WorkflowTransition};

// Step 3 (Phase 2) — accepted product state resolver
pub use accepted_state::{
    AcceptedContribution, AcceptedProductState, AcceptedStateError, AcceptedStateResolver,
    PendingCandidate,
};
pub use accepted_state_store::{AcceptedStateStore, StateStoreError};
pub use append_store::{AppendStore, JsonlStore};
pub use feature_index::{FeatureIndex, FeatureIndexEntry};
