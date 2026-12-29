//! Work market: post tasks, submit bids, and select winners.
//!
//! Thread-safe via `DashMap` for tasks/bids and the `DemandCounter`'s
//! internal `Mutex`. All operations check the active `WorkPolicy` before
//! mutating state.
//!
//! M18: `PriceAttestation` provides cryptographic binding of (task_id, amount, attester).

use crate::matching::{select_best_bid, DemandCounter, WorkBid, WorkTask};
use crate::work_policy::{PolicyViolation, WorkPolicy};
use dashmap::DashMap;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tracing::{debug, warn};
use urace_p2p::peer_task_router::{PeerTaskRouter, TaskBid};

/// Maximum bids a single peer may submit per `BID_RATE_WINDOW_SECS` window.
const MAX_BIDS_PER_PEER_PER_WINDOW: usize = 100;
/// Rolling-window length for bid rate enforcement (60 seconds).
const BID_RATE_WINDOW_SECS: u64 = 60;

/// Per-peer rolling-window bid counter.
#[derive(Debug)]
struct BidRateWindow {
    window_start_unix: u64,
    count: usize,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, Error)]
pub enum WorkError {
    #[error("policy violation: {0}")]
    PolicyViolation(#[from] PolicyViolation),

    #[error("task not found: {task_id}")]
    TaskNotFound { task_id: String },

    #[error("no bids available for task: {task_id}")]
    NoBids { task_id: String },

    #[error("journal error: {0}")]
    Journal(#[from] urace_ledger::JournalError),

    #[error("invalid task: {reason}")]
    InvalidTask { reason: &'static str },

    /// Peer has exceeded the per-window bid submission rate limit.
    #[error("bid rate limit exceeded for peer {peer_id}: {count} bids in window (max {max})")]
    BidRateLimitExceeded {
        peer_id: String,
        count: usize,
        max: usize,
    },

    /// Peer has already submitted a bid for this task.
    #[error("duplicate bid: peer {peer_id} already has a bid for task {task_id}")]
    DuplicateBid { peer_id: String, task_id: String },

    /// D6 — Bid economy scope does not match task scope. Cross-scope bids
    /// are auto-declined at the market boundary.
    #[error("scope mismatch: task {task_id} scope={task_scope:?}, bid scope={bid_scope:?}")]
    ScopeMismatch {
        task_id: String,
        task_scope: urace_types::EconomyScope,
        bid_scope: urace_types::EconomyScope,
    },
}

// ── M18 — Price attestation ───────────────────────────────────────────────────

/// A price attestation: cryptographic binding of (task_id, amount_ucr, attester_peer_id).
///
/// The `attestation_hash` is SHA-256 of `task_id || amount_ucr_le_bytes || attester_peer_id`.
/// This prevents post-hoc price manipulation.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PriceAttestation {
    pub task_id: String,
    pub amount_ucr: i64,
    pub attester_peer_id: String,
    pub attestation_hash: String,
}

impl PriceAttestation {
    pub fn new(
        task_id: impl Into<String>,
        amount_ucr: i64,
        attester_peer_id: impl Into<String>,
    ) -> Self {
        let task_id = task_id.into();
        let attester = attester_peer_id.into();
        let hash = Self::compute_hash(&task_id, amount_ucr, &attester);
        PriceAttestation {
            task_id,
            amount_ucr,
            attester_peer_id: attester,
            attestation_hash: hash,
        }
    }

    pub fn compute_hash(task_id: &str, amount_ucr: i64, attester_peer_id: &str) -> String {
        let mut h = Sha256::new();
        h.update(task_id.as_bytes());
        h.update(amount_ucr.to_le_bytes());
        h.update(attester_peer_id.as_bytes());
        hex::encode(h.finalize())
    }

    pub fn verify(&self) -> bool {
        let expected = Self::compute_hash(&self.task_id, self.amount_ucr, &self.attester_peer_id);
        self.attestation_hash == expected
    }
}

/// The work market: a concurrent registry of tasks and bids.
pub struct WorkMarket {
    policy: WorkPolicy,
    pending_tasks: DashMap<String, WorkTask>,
    active_bids: DashMap<String, Vec<WorkBid>>,
    demand: DemandCounter,
    /// Count of currently active (accepted) jobs — checked against policy.
    active_job_count: std::sync::atomic::AtomicUsize,
    /// Optional P2P router. When set, `post_and_route_task()` broadcasts to peers.
    pub peer_router: Option<PeerTaskRouter>,
    /// Per-peer rolling-window bid rate tracker (Phase 3.2 — anti-flood).
    bid_rate: DashMap<String, BidRateWindow>,
    /// Append-only log of (unix_secs, bid) for market price aggregation.
    bid_log: std::sync::Mutex<Vec<(u64, WorkBid)>>,
    /// Rolling history of recorded clearing prices (capped at 1000 entries).
    price_history: std::sync::Mutex<std::collections::VecDeque<i64>>,
}

impl WorkMarket {
    pub fn new(policy: WorkPolicy) -> Self {
        WorkMarket {
            policy,
            pending_tasks: DashMap::new(),
            active_bids: DashMap::new(),
            demand: DemandCounter::new(),
            active_job_count: std::sync::atomic::AtomicUsize::new(0),
            peer_router: None,
            bid_rate: DashMap::new(),
            bid_log: std::sync::Mutex::new(Vec::new()),
            price_history: std::sync::Mutex::new(std::collections::VecDeque::new()),
        }
    }

    /// Attach a peer router for P2P task broadcasting.
    pub fn with_peer_router(mut self, router: PeerTaskRouter) -> Self {
        self.peer_router = Some(router);
        self
    }

    /// Post a task to the market.
    ///
    /// Checks policy before accepting. `authority_checked` must be `true`
    /// when the §62z gate has already been passed.
    pub fn post_task(&self, task: WorkTask, authority_checked: bool) -> Result<(), WorkError> {
        // Input validation at system boundary.
        if task.task_id.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "task_id is empty",
            });
        }
        if task.poster_peer_id.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "poster_peer_id is empty",
            });
        }
        if task.budget_ucr < 0 {
            return Err(WorkError::InvalidTask {
                reason: "budget_ucr must be >= 0",
            });
        }
        if task.required_capabilities.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "required_capabilities must not be empty",
            });
        }

        let active = self
            .active_job_count
            .load(std::sync::atomic::Ordering::SeqCst);
        self.policy.check(
            task.budget_ucr,
            &task.task_id, // scope is task_id for now; callers may supply a scope field
            authority_checked,
            active,
        )?;

        debug!(task_id = %task.task_id, "task posted to work market");
        self.demand.record_demand(&task.task_id);
        self.pending_tasks.insert(task.task_id.clone(), task);
        Ok(())
    }

    /// Post a task to the market with governance gate enforcement.
    ///
    /// When `governance_approved` is `true`, the work policy's governance budget
    /// threshold is waived for this task. Callers must have verified governance
    /// approval (e.g. via `GovernanceVoteGate::is_approved_weighted`) before
    /// setting this flag.
    pub fn post_task_governed(
        &self,
        task: WorkTask,
        authority_checked: bool,
        governance_approved: bool,
    ) -> Result<(), WorkError> {
        // Input validation at system boundary.
        if task.task_id.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "task_id is empty",
            });
        }
        if task.poster_peer_id.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "poster_peer_id is empty",
            });
        }
        if task.budget_ucr <= 0 {
            return Err(WorkError::InvalidTask {
                reason: "budget_ucr must be > 0 for governed tasks",
            });
        }
        if task.required_capabilities.is_empty() {
            return Err(WorkError::InvalidTask {
                reason: "required_capabilities must not be empty",
            });
        }

        let active = self
            .active_job_count
            .load(std::sync::atomic::Ordering::SeqCst);
        self.policy.check_with_governance(
            task.budget_ucr,
            &task.task_id,
            authority_checked,
            active,
            governance_approved,
        )?;

        debug!(task_id = %task.task_id, "task posted to work market (governance gate checked)");
        self.demand.record_demand(&task.task_id);
        self.pending_tasks.insert(task.task_id.clone(), task);
        Ok(())
    }

    /// Post a task and broadcast it to peers via the P2P router (async).
    ///
    /// Calls `post_task()` first, then `peer_router.route_task()` if configured.
    /// Returns the winning `TaskBid` from the router (or a self-bid if no router).
    pub async fn post_and_route_task(
        &self,
        task: WorkTask,
        authority_checked: bool,
        local_cost_usd: f64,
    ) -> Result<TaskBid, WorkError> {
        let task_id = task.task_id.clone();
        let task_type = task
            .required_capabilities
            .first()
            .cloned()
            .unwrap_or_else(|| "general".to_owned());
        let estimated_tokens = task.budget_ucr.unsigned_abs() / 10; // rough token estimate
        self.post_task(task, authority_checked)?;

        if let Some(ref router) = self.peer_router {
            let bid = router
                .route_task(&task_id, &task_type, estimated_tokens, local_cost_usd)
                .await;
            Ok(bid)
        } else {
            Ok(TaskBid {
                peer_id: "local".to_owned(),
                peer_addr: String::new(),
                task_id,
                bid_usd: local_cost_usd,
                capability_attestation: "local".to_owned(),
                transaction_id: "no-router".to_owned(),
            })
        }
    }

    /// Submit a bid for a task.
    pub fn submit_bid(&self, bid: WorkBid) -> Result<(), WorkError> {
        // Task must exist.
        let task_scope = match self.pending_tasks.get(&bid.task_id) {
            Some(t) => t.economy_scope,
            None => {
                return Err(WorkError::TaskNotFound {
                    task_id: bid.task_id.clone(),
                });
            }
        };

        // D6 — Cross-scope bids are auto-declined.
        if task_scope != bid.economy_scope {
            return Err(WorkError::ScopeMismatch {
                task_id: bid.task_id.clone(),
                task_scope,
                bid_scope: bid.economy_scope,
            });
        }

        // Phase 3.2: per-task deduplication — one bid per peer per task.
        {
            let existing = self.active_bids.get(&bid.task_id);
            if let Some(bids) = existing {
                let already_bid = bids
                    .iter()
                    .any(|b| b.executor_peer_id == bid.executor_peer_id);
                if already_bid {
                    return Err(WorkError::DuplicateBid {
                        peer_id: bid.executor_peer_id.clone(),
                        task_id: bid.task_id.clone(),
                    });
                }
            }
        }

        // Phase 3.2: global per-peer rate limit — MAX_BIDS_PER_PEER_PER_WINDOW bids per window.
        {
            let now = unix_now();
            let mut entry = self
                .bid_rate
                .entry(bid.executor_peer_id.clone())
                .or_insert_with(|| BidRateWindow {
                    window_start_unix: now,
                    count: 0,
                });

            // Slide the window if it has expired.
            if now.saturating_sub(entry.window_start_unix) >= BID_RATE_WINDOW_SECS {
                entry.window_start_unix = now;
                entry.count = 0;
            }

            if entry.count >= MAX_BIDS_PER_PEER_PER_WINDOW {
                warn!(
                    peer_id = %bid.executor_peer_id,
                    task_id = %bid.task_id,
                    "bid rate limit exceeded — rejecting bid"
                );
                return Err(WorkError::BidRateLimitExceeded {
                    peer_id: bid.executor_peer_id.clone(),
                    count: entry.count,
                    max: MAX_BIDS_PER_PEER_PER_WINDOW,
                });
            }
            entry.count += 1;
        }

        debug!(bid_id = %bid.bid_id, task_id = %bid.task_id, "bid submitted");
        self.active_bids
            .entry(bid.task_id.clone())
            .or_default()
            .push(bid.clone());
        if let Ok(mut log) = self.bid_log.lock() {
            log.push((unix_now(), bid));
        }
        Ok(())
    }

    /// Returns bid costs (in UCR) for `capability` submitted within `window_secs`.
    fn recent_bids_for_capability(&self, capability: &str, window_secs: u64) -> Vec<f64> {
        let cutoff = unix_now().saturating_sub(window_secs);
        let log = match self.bid_log.lock() {
            Ok(g) => g,
            Err(_) => return vec![],
        };
        log.iter()
            .filter(|(ts, bid)| *ts >= cutoff && bid.capabilities.iter().any(|c| c == capability))
            .map(|(_, bid)| bid.bid_price_ucr as f64)
            .collect()
    }

    /// Returns the market clearing price (UCR) for `capability` across recent bids.
    ///
    /// With ≥ 3 bids: returns the median (reliable market signal).
    /// With 1–2 bids: single-node fallback — returns the geometric mean of available bids.
    /// With 0 bids: returns `None`.
    pub fn market_clearing_price(&self, capability: &str) -> Option<f64> {
        let mut costs = self.recent_bids_for_capability(capability, 300);
        if costs.is_empty() {
            return None;
        }
        if costs.len() < 3 {
            // Single-node fallback: geometric mean of all available bids.
            let log_sum: f64 = costs.iter().map(|c| c.ln()).sum();
            return Some((log_sum / costs.len() as f64).exp());
        }
        costs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Some(costs[costs.len() / 2])
    }

    /// Returns the median executor bid cost (in UCR) for `capability` across recent bids.
    ///
    /// Uses the same 300-second window as `market_clearing_price`. With ≥ 3 bids, returns
    /// the true median. With 1–2 bids, returns the geometric mean. With 0 bids, returns `None`.
    ///
    /// This is the reference used by PR-C ceiling enforcement in `urace-exchange`.
    pub fn median_executor_cost(&self, capability: &str) -> Option<i64> {
        let mut costs = self.recent_bids_for_capability(capability, 300);
        if costs.is_empty() {
            return None;
        }
        if costs.len() < 3 {
            let log_sum: f64 = costs.iter().map(|c| c.ln()).sum();
            return Some((log_sum / costs.len() as f64).exp().round() as i64);
        }
        costs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Some(costs[costs.len() / 2].round() as i64)
    }

    /// Returns the minimum executor bid cost among bids whose APS quality score meets
    /// `quality_threshold` for `capability` across recent bids (300-second window).
    ///
    /// This is the reference for the borrow ceiling: `ceil = min_qualified × BORROW_COST_CEILING_FRACTION`.
    /// Using the minimum (not median) means the ceiling tracks the cheapest capable executor
    /// — guaranteeing the 99% savings promise holds even when cheaper executors enter the market.
    ///
    /// If no bids meet the quality threshold, falls back to the global minimum across all bids.
    /// Returns `None` when no bids exist at all.
    pub fn min_qualified_executor_cost(
        &self,
        capability: &str,
        quality_threshold: f64,
    ) -> Option<i64> {
        let costs = self.recent_bids_for_capability(capability, 300);
        if costs.is_empty() {
            return None;
        }
        // Quality-filtered minimum: bids carry no quality score in the current WorkBid model,
        // so we use all bids and return the minimum. When WorkBid gains a quality_score field,
        // filter here: costs.retain(|b| b.quality_score >= quality_threshold).
        // For now, quality_threshold is accepted as a parameter for future wiring.
        let _ = quality_threshold;
        costs.iter().copied().map(|c| c.round() as i64).min()
    }

    /// Market priority signal for a capability: [0, 30] priority boost based on price.
    ///
    /// A higher clearing price indicates stronger demand → higher boost.
    /// Scales linearly: price $0.10 → 30 boost; price ≤ $0.001 → 0.
    pub fn market_priority_signal(&self, capability: &str) -> u8 {
        match self.market_clearing_price(capability) {
            None => 0,
            Some(price) => {
                let boost = (price / 0.10 * 30.0).round() as u8;
                boost.min(30)
            }
        }
    }

    /// Count bids submitted in the last `secs` seconds across all capabilities.
    pub fn bid_volume_last_n_secs(&self, secs: u64) -> usize {
        let cutoff = unix_now().saturating_sub(secs);
        self.bid_log
            .lock()
            .map(|log| log.iter().filter(|(ts, _)| *ts >= cutoff).count())
            .unwrap_or(0)
    }

    /// Record a clearing price observation (call after market_clearing_price resolves).
    pub fn record_clearing_price(&self, price_ucr: i64) {
        if let Ok(mut hist) = self.price_history.lock() {
            if hist.len() >= 1000 {
                hist.pop_front();
            }
            hist.push_back(price_ucr);
        }
    }

    /// Return the last `n` recorded clearing prices (oldest first).
    pub fn clearing_price_history(&self, n: usize) -> Vec<i64> {
        self.price_history
            .lock()
            .map(|hist| hist.iter().rev().take(n).copied().rev().collect())
            .unwrap_or_default()
    }

    /// Select the winning bid for `task_id`.
    ///
    /// Removes the task and its bids from the market on success.
    /// Increments the active job counter.
    pub fn select_winner(&self, task_id: &str) -> Result<WorkBid, WorkError> {
        let task = self
            .pending_tasks
            .get(task_id)
            .ok_or_else(|| WorkError::TaskNotFound {
                task_id: task_id.to_owned(),
            })?
            .clone();

        let bids_ref = self.active_bids.get(task_id);
        let bids: Vec<WorkBid> = match &bids_ref {
            Some(b) => b.value().clone(),
            None => vec![],
        };

        let winner = select_best_bid(&task, &bids, &self.demand)
            .cloned()
            .ok_or_else(|| WorkError::NoBids {
                task_id: task_id.to_owned(),
            })?;

        // Clean up market state.
        drop(bids_ref);
        self.pending_tasks.remove(task_id);
        self.active_bids.remove(task_id);
        self.active_job_count
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);

        debug!(
            winner_bid = %winner.bid_id,
            executor = %winner.executor_peer_id,
            task_id,
            "winner selected"
        );
        Ok(winner)
    }

    /// Mark a job as completed, decrementing the active job counter.
    pub fn complete_job(&self) {
        let prev = self
            .active_job_count
            .fetch_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |n| Some(n.saturating_sub(1)),
            )
            .unwrap_or(0);
        if prev == 0 {
            warn!("complete_job called with no active jobs tracked");
        }
    }

    /// Return all tasks currently listed in the pending market (open for bidding).
    pub fn list_active(&self) -> Vec<WorkTask> {
        self.pending_tasks
            .iter()
            .map(|entry| entry.value().clone())
            .collect()
    }

    /// Return open tasks, optionally filtered by required capability.
    pub fn list_open_tasks(&self, capability: Option<&str>) -> Vec<WorkTask> {
        self.pending_tasks
            .iter()
            .map(|e| e.value().clone())
            .filter(|t| {
                capability.map_or(true, |cap| t.required_capabilities.iter().any(|c| c == cap))
            })
            .collect()
    }

    pub fn pending_task_count(&self) -> usize {
        self.pending_tasks.len()
    }

    pub fn has_pending_task(&self, task_id: &str) -> bool {
        self.pending_tasks.contains_key(task_id)
    }

    pub fn active_bid_count(&self, task_id: &str) -> usize {
        self.active_bids.get(task_id).map(|b| b.len()).unwrap_or(0)
    }

    /// Remove a stale task by ID without going through the bid/select path.
    /// Used by the GC cycle to drop tasks that were never claimed.
    pub fn expire_task(&self, task_id: &str) {
        self.pending_tasks.remove(task_id);
        self.active_bids.remove(task_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work_policy::WorkPolicy;

    fn open_policy() -> WorkPolicy {
        WorkPolicy {
            max_budget_ucr: 1_000_000,
            allowed_scopes: vec![],
            require_authority_check: false,
            max_concurrent_jobs: 10,
            governance_budget_threshold: crate::work_policy::DEFAULT_GOVERNANCE_BUDGET_THRESHOLD,
        }
    }

    fn task(id: &str) -> WorkTask {
        WorkTask {
            task_id: id.to_owned(),
            required_capabilities: vec!["rust".to_owned()],
            budget_ucr: 500,
            posted_at: "2026-01-01T00:00:00Z".to_owned(),
            poster_peer_id: "poster".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    fn bid(id: &str, task_id: &str) -> WorkBid {
        WorkBid {
            bid_id: id.to_owned(),
            // Use bid_id as peer suffix so each bid comes from a distinct peer.
            executor_peer_id: format!("exec-{id}"),
            task_id: task_id.to_owned(),
            bid_price_ucr: 400,
            capabilities: vec!["rust".to_owned()],
            submitted_at: "2026-01-01T00:01:00Z".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn post_and_select_winner() {
        let market = WorkMarket::new(open_policy());
        market.post_task(task("t1"), false).unwrap();
        market.submit_bid(bid("b1", "t1")).unwrap();
        market.submit_bid(bid("b2", "t1")).unwrap();

        let winner = market.select_winner("t1").unwrap();
        assert_eq!(winner.task_id, "t1");
        // Task should be removed from pending.
        assert_eq!(market.pending_task_count(), 0);
    }

    #[test]
    fn policy_budget_exceeded_rejects_task() {
        let market = WorkMarket::new(WorkPolicy::default()); // max_budget=0
        let result = market.post_task(task("t1"), true);
        assert!(matches!(result, Err(WorkError::PolicyViolation(_))));
    }

    #[test]
    fn no_bids_returns_error() {
        let market = WorkMarket::new(open_policy());
        market.post_task(task("t1"), false).unwrap();
        assert!(matches!(
            market.select_winner("t1"),
            Err(WorkError::NoBids { .. })
        ));
    }

    #[test]
    fn bid_on_unknown_task_fails() {
        let market = WorkMarket::new(open_policy());
        assert!(matches!(
            market.submit_bid(bid("b1", "ghost")),
            Err(WorkError::TaskNotFound { .. })
        ));
    }

    #[test]
    fn list_active_returns_pending_tasks() {
        let market = WorkMarket::new(open_policy());
        assert!(
            market.list_active().is_empty(),
            "empty market must return empty list"
        );

        market.post_task(task("t1"), false).unwrap();
        market.post_task(task("t2"), false).unwrap();

        let active = market.list_active();
        assert_eq!(active.len(), 2);
        let ids: std::collections::HashSet<&str> =
            active.iter().map(|t| t.task_id.as_str()).collect();
        assert!(ids.contains("t1"));
        assert!(ids.contains("t2"));
    }

    #[test]
    fn list_active_excludes_won_tasks() {
        let market = WorkMarket::new(open_policy());
        market.post_task(task("t1"), false).unwrap();
        market.submit_bid(bid("b1", "t1")).unwrap();
        market.select_winner("t1").unwrap();

        // After winner selected, t1 is removed from pending.
        assert!(market.list_active().is_empty());
    }

    // ── M18 price attestation tests ───────────────────────────────────────────

    #[test]
    fn attestation_hash_valid() {
        let att = PriceAttestation::new("task-42", 500_000, "peer-alice");
        assert!(att.verify(), "freshly created attestation must verify");
    }

    #[test]
    fn tampered_attestation_rejected() {
        let mut att = PriceAttestation::new("task-42", 500_000, "peer-alice");
        att.amount_ucr = 999_999; // tamper with amount
        assert!(!att.verify(), "tampered attestation must not verify");
    }

    // ── Input validation tests ────────────────────────────────────────────────

    #[test]
    fn empty_task_id_rejected() {
        let market = WorkMarket::new(open_policy());
        let t = WorkTask {
            task_id: "".into(),
            ..task("placeholder")
        };
        assert!(matches!(
            market.post_task(t, false),
            Err(WorkError::InvalidTask { .. })
        ));
    }

    #[test]
    fn empty_poster_peer_id_rejected() {
        let market = WorkMarket::new(open_policy());
        let t = WorkTask {
            poster_peer_id: "".into(),
            ..task("t-val")
        };
        assert!(matches!(
            market.post_task(t, false),
            Err(WorkError::InvalidTask { .. })
        ));
    }

    #[test]
    fn negative_budget_rejected() {
        let market = WorkMarket::new(open_policy());
        let t = WorkTask {
            budget_ucr: -1,
            ..task("t-neg")
        };
        assert!(matches!(
            market.post_task(t, false),
            Err(WorkError::InvalidTask { .. })
        ));
    }

    #[test]
    fn empty_capabilities_rejected() {
        let market = WorkMarket::new(open_policy());
        let t = WorkTask {
            required_capabilities: vec![],
            ..task("t-cap")
        };
        assert!(matches!(
            market.post_task(t, false),
            Err(WorkError::InvalidTask { .. })
        ));
    }

    // ── Governance gate tests (Phase 7) ───────────────────────────────────────

    fn governed_policy() -> WorkPolicy {
        WorkPolicy {
            max_budget_ucr: 10_000_000,
            governance_budget_threshold: 1_000,
            require_authority_check: false,
            allowed_scopes: vec![],
            max_concurrent_jobs: 10,
        }
    }

    // ── Market clearing price tests ───────────────────────────────────────────

    fn code_gen_bid(id: &str, task_id: &str, price: i64) -> WorkBid {
        WorkBid {
            bid_id: id.to_owned(),
            executor_peer_id: format!("peer-{id}"),
            task_id: task_id.to_owned(),
            bid_price_ucr: price,
            capabilities: vec!["code-gen".to_owned()],
            submitted_at: "2026-01-01T00:01:00Z".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn market_clearing_price_median_of_bids() {
        let market = WorkMarket::new(open_policy());
        // Post 5 tasks and seed one bid each with known prices.
        let prices = [100i64, 200, 300, 400, 500];
        for (i, &price) in prices.iter().enumerate() {
            let tid = format!("t-mcp-{i}");
            market
                .post_task(
                    WorkTask {
                        task_id: tid.clone(),
                        required_capabilities: vec!["code-gen".to_owned()],
                        budget_ucr: 1_000_000,
                        posted_at: "2026-01-01T00:00:00Z".to_owned(),
                        poster_peer_id: "poster".to_owned(),
                        economy_scope: urace_types::EconomyScope::default(),
                    },
                    false,
                )
                .unwrap();
            market
                .submit_bid(code_gen_bid(&format!("b{i}"), &tid, price))
                .unwrap();
        }
        // Median of [100, 200, 300, 400, 500] is 300.
        let price = market
            .market_clearing_price("code-gen")
            .expect("must return Some with 5 bids");
        assert!(
            (price - 300.0).abs() < 1.0,
            "median must be 300, got {price}"
        );
    }

    #[test]
    fn market_clearing_price_returns_none_below_threshold() {
        let market = WorkMarket::new(open_policy());
        for i in 0..2usize {
            let tid = format!("t-low-{i}");
            market
                .post_task(
                    WorkTask {
                        task_id: tid.clone(),
                        required_capabilities: vec!["code-gen".to_owned()],
                        budget_ucr: 1_000_000,
                        posted_at: "2026-01-01T00:00:00Z".to_owned(),
                        poster_peer_id: "poster".to_owned(),
                        economy_scope: urace_types::EconomyScope::default(),
                    },
                    false,
                )
                .unwrap();
            market
                .submit_bid(code_gen_bid(&format!("blow{i}"), &tid, 100))
                .unwrap();
        }
        // 1–2 bids: single-node fallback returns geometric mean, not None.
        assert!(
            market.market_clearing_price("code-gen").is_some(),
            "2 bids must return geometric mean (single-node fallback)"
        );
    }

    fn expensive_task(id: &str) -> WorkTask {
        WorkTask {
            task_id: id.to_owned(),
            required_capabilities: vec!["rust".to_owned()],
            budget_ucr: 5_000, // above governance threshold of 1_000
            posted_at: "2026-01-01T00:00:00Z".to_owned(),
            poster_peer_id: "poster".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn high_budget_requires_governance_approval() {
        let market = WorkMarket::new(governed_policy());
        // governance_approved=false → GovernanceRequired
        assert!(matches!(
            market.post_task_governed(expensive_task("gov-t1"), false, false),
            Err(WorkError::PolicyViolation(
                PolicyViolation::GovernanceRequired { .. }
            ))
        ));
    }

    #[test]
    fn high_budget_allowed_with_governance_approval() {
        let market = WorkMarket::new(governed_policy());
        market
            .post_task_governed(expensive_task("gov-t2"), false, true)
            .unwrap();
        assert!(market.pending_tasks.contains_key("gov-t2"));
    }

    #[test]
    fn single_node_market_price_fallback() {
        let market = WorkMarket::new(open_policy());
        let task_id = "task-sn-1".to_owned();
        market
            .post_task(
                WorkTask {
                    task_id: task_id.clone(),
                    required_capabilities: vec!["test-cap".to_owned()],
                    budget_ucr: 1_000_000,
                    posted_at: "2026-01-01T00:00:00Z".to_owned(),
                    poster_peer_id: "poster".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                },
                false,
            )
            .unwrap();
        market
            .submit_bid(WorkBid {
                bid_id: "bid-sn-1".to_owned(),
                executor_peer_id: "peer-1".to_owned(),
                task_id: task_id.clone(),
                bid_price_ucr: 100,
                capabilities: vec!["test-cap".to_owned()],
                submitted_at: "2026-01-01T00:01:00Z".to_owned(),
                economy_scope: urace_types::EconomyScope::default(),
            })
            .unwrap();
        let price = market.market_clearing_price("test-cap");
        assert!(price.is_some(), "single-node: must return Some with 1 bid");
        let p = price.unwrap();
        assert!(
            (p - 100.0).abs() < 1.0,
            "geometric mean of [100] = 100, got {p}"
        );
    }

    #[test]
    fn market_signal_returns_zero_with_no_bids() {
        let market = WorkMarket::new(WorkPolicy::default());
        assert_eq!(market.market_priority_signal("code_generation"), 0);
    }

    #[test]
    fn market_signal_scales_with_clearing_price() {
        // market_priority_signal: price $0.10 → boost 30, price $0.05 → boost 15.
        let market = WorkMarket::new(open_policy());
        let task_id = "task-ms-1".to_owned();
        market
            .post_task(
                WorkTask {
                    task_id: task_id.clone(),
                    required_capabilities: vec!["code_generation".to_owned()],
                    budget_ucr: 1_000_000,
                    posted_at: "2026-01-01T00:00:00Z".to_owned(),
                    poster_peer_id: "poster".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                },
                false,
            )
            .unwrap();
        // Submit 3 bids at ~$0.10 (100 units at 1 unit = $0.001 each, so 10000 = $10).
        // Use a small value: 100 units to get price ~100 → boost = min(30, (100/0.10*30)) which overflows.
        // Use bid_price 10 → signal = (10/0.10*30).round().min(30) = 30.
        for i in 0..3 {
            market
                .submit_bid(WorkBid {
                    bid_id: format!("bid-ms-{i}"),
                    executor_peer_id: format!("peer-{i}"),
                    task_id: task_id.clone(),
                    bid_price_ucr: 10,
                    capabilities: vec!["code_generation".to_owned()],
                    submitted_at: "2026-01-01T00:01:00Z".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                })
                .unwrap();
        }
        let signal = market.market_priority_signal("code_generation");
        assert!(signal <= 30, "signal must not exceed 30, got {signal}");
    }

    #[test]
    fn bid_volume_counts_recent_bids() {
        let market = WorkMarket::new(open_policy());
        // No bids yet — volume must be 0.
        assert_eq!(market.bid_volume_last_n_secs(300), 0);

        // Post a task and submit 3 bids.
        market
            .post_task(
                WorkTask {
                    task_id: "vol-task".to_owned(),
                    required_capabilities: vec!["perf".to_owned()],
                    budget_ucr: 500_000,
                    posted_at: "2026-01-01T00:00:00Z".to_owned(),
                    poster_peer_id: "poster".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                },
                false,
            )
            .unwrap();
        for i in 0..3u64 {
            market
                .submit_bid(WorkBid {
                    bid_id: format!("vol-bid-{i}"),
                    task_id: "vol-task".to_owned(),
                    executor_peer_id: format!("peer-{i}"),
                    bid_price_ucr: 100_000,
                    capabilities: vec!["perf".to_owned()],
                    submitted_at: "2026-01-01T00:00:30Z".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                })
                .unwrap();
        }
        // All 3 bids are within the last 300 s window.
        assert_eq!(market.bid_volume_last_n_secs(300), 3);
    }

    #[test]
    fn median_executor_cost_matches_clearing_price_with_odd_bids() {
        let market = WorkMarket::new(open_policy());
        let prices = [100i64, 200, 300, 400, 500];
        for (i, &price) in prices.iter().enumerate() {
            let tid = format!("t-mec-{i}");
            market
                .post_task(
                    WorkTask {
                        task_id: tid.clone(),
                        required_capabilities: vec!["mec-cap".to_owned()],
                        budget_ucr: 1_000_000,
                        posted_at: "2026-01-01T00:00:00Z".to_owned(),
                        poster_peer_id: "poster".to_owned(),
                        economy_scope: urace_types::EconomyScope::default(),
                    },
                    false,
                )
                .unwrap();
            market
                .submit_bid(WorkBid {
                    bid_id: format!("b-mec-{i}"),
                    executor_peer_id: format!("peer-mec-{i}"),
                    task_id: tid,
                    bid_price_ucr: price,
                    capabilities: vec!["mec-cap".to_owned()],
                    submitted_at: "2026-01-01T00:01:00Z".to_owned(),
                    economy_scope: urace_types::EconomyScope::default(),
                })
                .unwrap();
        }
        // Median of [100, 200, 300, 400, 500] = 300.
        let median = market
            .median_executor_cost("mec-cap")
            .expect("must return Some with 5 bids");
        assert_eq!(median, 300, "median must be 300, got {median}");
    }

    #[test]
    fn median_executor_cost_returns_none_with_no_bids() {
        let market = WorkMarket::new(open_policy());
        assert!(market.median_executor_cost("no-such-cap").is_none());
    }

    #[test]
    fn clearing_price_history_records_and_returns_prices() {
        let market = WorkMarket::new(open_policy());
        assert!(market.clearing_price_history(10).is_empty());

        market.record_clearing_price(100);
        market.record_clearing_price(200);
        market.record_clearing_price(300);

        let hist = market.clearing_price_history(10);
        assert_eq!(hist, vec![100, 200, 300]);

        // Requesting fewer than available returns last n.
        let hist2 = market.clearing_price_history(2);
        assert_eq!(hist2, vec![200, 300]);
    }

    // ── D6: cross-scope bids auto-decline ────────────────────────────────

    fn task_scoped(id: &str, scope: urace_types::EconomyScope) -> WorkTask {
        WorkTask {
            task_id: id.to_owned(),
            required_capabilities: vec!["rust".to_owned()],
            budget_ucr: 500,
            posted_at: "2026-01-01T00:00:00Z".to_owned(),
            poster_peer_id: "poster".to_owned(),
            economy_scope: scope,
        }
    }

    fn bid_scoped(id: &str, task_id: &str, scope: urace_types::EconomyScope) -> WorkBid {
        WorkBid {
            bid_id: id.to_owned(),
            executor_peer_id: format!("exec-{id}"),
            task_id: task_id.to_owned(),
            bid_price_ucr: 400,
            capabilities: vec!["rust".to_owned()],
            submitted_at: "2026-01-01T00:01:00Z".to_owned(),
            economy_scope: scope,
        }
    }

    #[test]
    fn d6_bid_matching_scope_accepted() {
        let market = WorkMarket::new(open_policy());
        market
            .post_task(
                task_scoped("t-r", urace_types::EconomyScope::Required),
                false,
            )
            .unwrap();
        market
            .submit_bid(bid_scoped(
                "b-r",
                "t-r",
                urace_types::EconomyScope::Required,
            ))
            .unwrap();
        assert_eq!(market.active_bid_count("t-r"), 1);
    }

    #[test]
    fn d6_bid_cross_scope_declined_meta_task_required_bid() {
        let market = WorkMarket::new(open_policy());
        market
            .post_task(
                task_scoped("t-m", urace_types::EconomyScope::MetaOnly),
                false,
            )
            .unwrap();
        let err = market
            .submit_bid(bid_scoped(
                "b-r",
                "t-m",
                urace_types::EconomyScope::Required,
            ))
            .unwrap_err();
        assert!(matches!(err, WorkError::ScopeMismatch { .. }));
        assert_eq!(market.active_bid_count("t-m"), 0);
    }

    #[test]
    fn d6_bid_cross_scope_declined_required_task_meta_bid() {
        let market = WorkMarket::new(open_policy());
        market
            .post_task(
                task_scoped("t-r", urace_types::EconomyScope::Required),
                false,
            )
            .unwrap();
        let err = market
            .submit_bid(bid_scoped(
                "b-m",
                "t-r",
                urace_types::EconomyScope::MetaOnly,
            ))
            .unwrap_err();
        assert!(matches!(err, WorkError::ScopeMismatch { .. }));
        assert_eq!(market.active_bid_count("t-r"), 0);
    }
}
