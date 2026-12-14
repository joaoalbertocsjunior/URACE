//! Runtime broadcast events — emitted by the loop for in-process subscribers.
//!
//! The TUI and any other live consumers subscribe via
//! `LoopContext::event_bcast.subscribe()`.  The channel is lossy (broadcast
//! drops slow receivers) so subscribers should not rely on receiving every event.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RuntimeEvent {
    /// Emitted at the end of every cycle with a snapshot of key counters.
    CycleCompleted {
        cycle: u64,
        work_queue_len: usize,
        credit_balance_ucr: i64,
        last_cycle_at: String,
    },
    /// Emitted when UCR is credited to the daemon after a mint signal.
    CreditMinted {
        goal_id: String,
        amount_ucr: i64,
    },
    /// Emitted when §62z denies a task at the governance path check.
    AuthorityDenied {
        scope: String,
        task_id: String,
        gate: String,
    },
    /// Emitted just before a task is submitted to the executor pool.
    TaskQueued {
        task_id: String,
        capability: String,
    },
    /// Emitted when a task executes successfully and passes quality scoring.
    TaskCompleted {
        task_id: String,
        score_delta: f64,
    },
    /// Emitted when local or remote execution returns an error.
    TaskFailed {
        task_id: String,
        reason: String,
    },
    /// Emitted when settlement is skipped due to authority denial or no rail configured.
    SettlementSkipped {
        reason: String,
        goal_id: String,
    },
    /// Emitted when all active goals have a non-negative score_delta, signalling the
    /// improvement loop has converged. The loop continues running in maintenance mode;
    /// this event is for operator visibility only.
    AllGoalsMet {
        goal_count: usize,
    },
    /// Emitted when cumulative spend reaches `resources.max_total_usd`. Dispatch is
    /// skipped for this cycle; the loop itself keeps running (operator controls shutdown).
    BudgetExhausted {
        spent_usd: f64,
        ceiling_usd: f64,
    },
    /// Emitted when a re-worked task scores below the previously accepted score by more
    /// than the regression tolerance (0.05). Acceptance and mint are skipped.
    RegressionDetected {
        task_id: String,
        previous_score: f64,
        current_score: f64,
    },
    /// Emitted when a task is served from the local asset registry cache (100% cost saving).
    CacheHit {
        task_id: String,
        asset_id: String,
    },
    /// Emitted when a peer's circuit breaker opens (3 failures) or resets (60s elapsed).
    PeerCircuitBreakerChanged {
        peer_id: String,
        open: bool,
    },
    /// Emitted when a new asset is registered in the local `AssetRegistry` after task completion.
    AssetRegistered {
        feature_id: String,
        capability_tag: String,
        owner_peer_id: String,
    },
    /// Emitted after a P2P bid round completes, listing all received bids for observability.
    BidReceived {
        task_id: String,
        /// All competing bids: (peer_id, bid_usd).
        bids: Vec<(String, f64)>,
        /// The winning peer, or `None` when falling back to local execution.
        winner_peer_id: Option<String>,
        direct_cost_usd: f64,
    },
    /// Emitted when the shutdown sentinel file is detected; signals clean exit.
    Shutdown,
    /// Emitted when a new peer joins the routing table.
    PeerConnected { peer_id: String },
    /// Emitted when a peer is removed from the routing table.
    PeerDropped { peer_id: String },
    /// Emitted when settlement fails permanently after exhausting retries.
    SettlementFailed { reason: String },
    /// Emitted when an executor class becomes unavailable (timeout, 429, auth failure, etc.).
    /// TUI uses this to show per-class status indicators.
    ExecutorUnavailable {
        /// ExecutorClass name (e.g. "AIAgent", "LLMApi", "NativeProcess").
        class: String,
        /// Human-readable reason (e.g. "request timeout", "rate limit").
        reason: String,
        /// Suggested retry delay in seconds (from circuit breaker / retry policy).
        retry_in_secs: u64,
    },
}
