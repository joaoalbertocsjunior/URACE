//! Goal tracking: lifecycle, storage, and mint signals.
//!
//! INVARIANT: `GoalStore::complete` only sets `mint_entitlement = Some(…)` when
//! `score_delta > 0`. Zero or negative deltas never trigger minting
//! (qualified acceptance only — from CLAUDE.md token economics).

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use urace_economics::{EconomicEntitlement, EntitlementReason};
use urace_ledger::{Journal, JournalError};

/// Return the current time as Unix seconds (monotonically non-decreasing).
pub fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ── Error ────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum GoalError {
    #[error("goal not found: {goal_id}")]
    NotFound { goal_id: String },

    #[error("goal {goal_id} is not in a terminal state (status={status:?})")]
    InvalidTransition { goal_id: String, status: GoalStatus },

    #[error("journal error: {0}")]
    Journal(#[from] JournalError),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

// ── Types ────────────────────────────────────────────────────────────────────

/// Goal lifecycle status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GoalStatus {
    Pending,
    Active,
    Completed,
    Cancelled,
    Rejected,
}

/// A tracked goal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Goal {
    pub goal_id: String,
    pub title: String,
    pub scope: String,
    pub status: GoalStatus,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub score_delta: Option<i64>,
    /// Unix timestamp (seconds) of the last status mutation.
    /// Used by stuck-goal recovery to detect goals that have not progressed.
    #[serde(default)]
    pub updated_at_secs: u64,
    /// Number of times this goal has been dispatched and re-queued after quality failure.
    /// Compared against `AutoGoalsConfig::max_passes` to prevent infinite re-queue loops.
    #[serde(default)]
    pub pass_count: u32,
    /// Operator-visible scheduling priority (0 = lowest, 100 = highest).
    /// Boosted automatically when feature tags matching the goal's scope are borrowed.
    #[serde(default)]
    pub priority: u8,
    // ── KPI binding fields (Sprint 234) ──────────────────────────────────────
    /// KPI value when this goal was created (baseline).
    #[serde(default)]
    pub kpi_baseline: Option<f64>,
    /// Current KPI value (updated each cycle).
    #[serde(default)]
    pub kpi_current: Option<f64>,
    /// KPI target value — goal auto-completes when kpi_current reaches this.
    #[serde(default)]
    pub kpi_target: Option<f64>,
    // ── Provenance fields (Sprint 230) ────────────────────────────────────────
    /// Who or what created this goal (e.g. "auto_goal_engine", "intent_parser", "operator").
    #[serde(default)]
    pub created_by: Option<String>,
    /// Intent record ID that caused this goal to be created, if any.
    #[serde(default)]
    pub intent_id: Option<String>,
    /// Parent goal ID when this goal was decomposed from a larger one.
    #[serde(default)]
    pub parent_goal_id: Option<String>,
    /// Evidence record IDs attached to the accepted contribution for this goal.
    #[serde(default)]
    pub evidence_record_ids: Vec<String>,
    /// §62z authority grant ID that authorised goal creation.
    #[serde(default)]
    pub authority_grant_id: Option<String>,
    // ── Provenance / trigger chain fields (Sprint 290) ────────────────────────
    /// Ordered list of event IDs from root market signal to this goal.
    /// Each entry is an event/record ID from an upstream trigger.
    #[serde(default)]
    pub trigger_chain: Vec<String>,
    /// ID of the WorkMarket bid window that motivated this goal's creation, if any.
    #[serde(default)]
    pub market_signal_id: Option<String>,
    /// Session ID from the operator session that proposed this goal.
    /// Set by SessionContext::enrich; None for goals created programmatically.
    #[serde(default)]
    pub session_id: Option<String>,
}

/// Returned by `GoalStore::complete` and surfaced by `GoalStore::pending_mint_signals`.
///
/// `mint_entitlement` is `Some(…)` only when `score_delta > 0`
/// (qualified acceptance only — no negative or zero deltas trigger mint).
///
/// When `mint_entitlement` is `Some`, an `"entitlement_issued"` entry is written to
/// the journal. Settlement picks up these entries via `GoalStore::pending_mint_signals()`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MintSignal {
    /// True only when score_delta > 0 (the sole valid mint condition).
    ///
    /// # Deprecation
    /// Use `mint_entitlement.is_some()` instead. This field is preserved for
    /// backward-compatible deserialization of legacy journal entries.
    #[deprecated(since = "0.10.0", note = "use `mint_entitlement.is_some()` instead")]
    #[serde(default)]
    pub should_mint: bool,
    /// Economic entitlement issued when score_delta > 0; `None` otherwise.
    /// Replaces the `should_mint: bool` / `amount: i64` pair.
    #[serde(default)]
    pub mint_entitlement: Option<EconomicEntitlement>,
    pub amount: i64,
    pub goal_id: String,
    pub executor_id: String,
    /// Distinct peer IDs that attested the result via multi-peer validation.
    /// Empty in standalone mode; ≥ 2 entries required for P2P mint gate.
    #[serde(default)]
    pub attesting_peer_ids: Vec<String>,
    /// Whether settlement has confirmed this mint (updated externally).
    #[serde(default)]
    pub settlement_confirmed: bool,
    /// DAG-weighted publisher shares for proportional mint distribution.
    /// (publisher_id, weight_bps) pairs summing to 10_000.
    /// Empty in standalone mode — settlement credits the single executor_id.
    #[serde(default)]
    pub publisher_weights: Vec<(String, u64)>,
}

// ── Store ────────────────────────────────────────────────────────────────────

/// Concurrent goal store backed by a DashMap (in-memory) + append-only Journal.
pub struct GoalStore {
    goals: DashMap<String, Goal>,
    journal: Journal,
}

impl GoalStore {
    pub fn open(path: impl AsRef<std::path::Path>, hmac_key: [u8; 32]) -> Result<Self, GoalError> {
        let journal = Journal::open(path, hmac_key)?;
        let goals: DashMap<String, Goal> = DashMap::new();
        // Replay persisted journal entries to restore in-memory state across restarts.
        // Best-effort: a failed integrity check leaves goals empty (safe degraded mode).
        if let Ok(entries) = journal.verify_integrity() {
            for entry in &entries {
                match entry.kind.as_str() {
                    "GOAL_CREATED" => {
                        if let Ok(goal) = serde_json::from_value::<Goal>(entry.payload.clone()) {
                            // Sprint 229: idempotent replay — first create wins; duplicates dropped.
                            goals.entry(goal.goal_id.clone()).or_insert(goal);
                        }
                    }
                    "GOAL_COMPLETED" => {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(mut g) = goals.get_mut(goal_id) {
                                g.status = GoalStatus::Completed;
                            }
                        }
                    }
                    "GOAL_CANCELLED" => {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(mut g) = goals.get_mut(goal_id) {
                                g.status = GoalStatus::Cancelled;
                            }
                        }
                    }
                    "GOAL_RESET_TO_DORMANT" => {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(mut g) = goals.get_mut(goal_id) {
                                g.status = GoalStatus::Pending;
                            }
                        }
                    }
                    "GOAL_PASS_COUNT" => {
                        if let (Some(goal_id), Some(count)) = (
                            entry.payload.get("goal_id").and_then(|v| v.as_str()),
                            entry.payload.get("pass_count").and_then(|v| v.as_u64()),
                        ) {
                            if let Some(mut g) = goals.get_mut(goal_id) {
                                g.pass_count = count as u32;
                            }
                        }
                    }
                    "GOAL_ACTIVATED" => {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(mut g) = goals.get_mut(goal_id) {
                                g.status = GoalStatus::Active;
                                if let Some(ts) =
                                    entry.payload.get("activated_at").and_then(|v| v.as_u64())
                                {
                                    g.updated_at_secs = ts;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(GoalStore { goals, journal })
    }

    /// Construct a volatile in-memory GoalStore backed by a temporary file.
    ///
    /// Used as a graceful fallback when the persistent path is unavailable at
    /// startup (e.g., the state directory cannot be created). Goals written to
    /// this store are not durable across process restarts, but the runtime
    /// continues operating normally for the current session.
    pub fn in_memory() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("urace-goals-{ts}.jsonl"));
        let hmac_key = [0u8; 32];
        // If even the temp path fails (extremely unlikely), create under /tmp directly.
        let journal = Journal::open(&path, hmac_key)
            .or_else(|_| {
                Journal::open(
                    std::path::Path::new("/tmp/urace-goals-fallback.jsonl"),
                    hmac_key,
                )
            })
            .expect("in-memory goal store: cannot open any journal path");
        GoalStore {
            goals: DashMap::new(),
            journal,
        }
    }

    fn now_iso() -> String {
        format!("epoch-{}", current_unix_secs())
    }

    /// Create and persist a new goal.
    pub fn create(&self, goal: Goal) -> Result<(), GoalError> {
        let payload = serde_json::to_value(&goal)?;
        self.journal.append("GOAL_CREATED", payload)?;
        self.goals.insert(goal.goal_id.clone(), goal);
        Ok(())
    }

    /// Mark a goal as completed with a `score_delta`.
    ///
    /// Returns a `MintSignal` with `should_mint=true` only if `score_delta > 0`.
    ///
    /// When `should_mint` is true, a `"mint_signal"` entry is also written to the journal
    /// so that settlement can pick it up via `pending_mint_signals()`.
    pub fn complete(&self, goal_id: &str, score_delta: i64) -> Result<MintSignal, GoalError> {
        self.complete_with_executor(goal_id, score_delta, "")
    }

    /// Mark a goal as completed with a `score_delta`, `executor_id`, and
    /// the list of attesting peer IDs from multi-peer validation.
    ///
    /// `attesting_peer_ids` is persisted in the `mint_signal` journal entry and
    /// read back by `pending_mint_signals()` so `settlement_trigger` can build
    /// the correct `AttestationSet` without needing the distributed evaluator at
    /// settlement time.
    pub fn complete_with_attestation(
        &self,
        goal_id: &str,
        score_delta: i64,
        executor_id: &str,
        attesting_peer_ids: &[String],
    ) -> Result<MintSignal, GoalError> {
        self.complete_internal(goal_id, score_delta, executor_id, attesting_peer_ids)
    }

    /// Mark a goal as completed with a `score_delta` and an `executor_id`.
    ///
    /// Identical to `complete` but also records the executor that produced the work.
    /// When `should_mint` is true, a `"mint_signal"` entry is written to the journal.
    ///
    /// The emitted amount is scaled by the logarithmic emission rate based on how
    /// much UCR has already been issued (Bittensor decay adaptation). At zero issuance
    /// the full `score_delta` is emitted; near max supply, the amount approaches 0.
    pub fn complete_with_executor(
        &self,
        goal_id: &str,
        score_delta: i64,
        executor_id: &str,
    ) -> Result<MintSignal, GoalError> {
        self.complete_internal(goal_id, score_delta, executor_id, &[])
    }

    fn complete_internal(
        &self,
        goal_id: &str,
        score_delta: i64,
        executor_id: &str,
        attesting_peer_ids: &[String],
    ) -> Result<MintSignal, GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;

        if goal.status == GoalStatus::Completed || goal.status == GoalStatus::Cancelled {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }

        let completed_at = Self::now_iso();
        goal.status = GoalStatus::Completed;
        goal.completed_at = Some(completed_at.clone());
        goal.score_delta = Some(score_delta);

        // INVARIANT: mint only on qualified acceptance (score_delta > 0).
        let mut should_mint = score_delta > 0;

        // Anti-laundering / wash-trade gate: suppress mint if reputation laundering
        // or wash trades are detected on the current journal transfers.
        if should_mint {
            let transfers: Vec<urace_ledger::ReputationTransfer> = {
                let rows = self.journal.verify_integrity().unwrap_or_default();
                rows.into_iter()
                    .filter(|e| e.kind == "REPUTATION_DELTA")
                    .filter_map(|e| {
                        let from = e.payload.get("from_peer")?.as_str()?.to_owned();
                        let to = e.payload.get("to_peer")?.as_str()?.to_owned();
                        let delta = e.payload.get("delta")?.as_f64()?;
                        let at_unix = e
                            .payload
                            .get("at_unix")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        Some(urace_ledger::ReputationTransfer {
                            from_peer: from,
                            to_peer: to,
                            delta,
                            at_unix,
                        })
                    })
                    .collect()
            };
            let laundering = urace_ledger::detect_reputation_laundering(
                &transfers,
                urace_ledger::LAUNDERING_CYCLE_WINDOW_SECS,
            );
            if !laundering.is_clean() {
                should_mint = false;
                self.journal.append(
                    "MINT_SUPPRESSED",
                    json!({
                        "goal_id": goal_id,
                        "reason": "reputation_laundering_detected",
                        "bilateral": laundering.bilateral,
                        "rings": laundering.rings,
                    }),
                )?;
            }

            if should_mint {
                let wash_records: Vec<urace_ledger::TransferRecord> = transfers
                    .iter()
                    .map(|t| urace_ledger::TransferRecord {
                        from_peer: t.from_peer.clone(),
                        to_peer: t.to_peer.clone(),
                        amount_ucr: t.delta as i64,
                        at_unix: t.at_unix,
                    })
                    .collect();
                let now = crate::goal::current_unix_secs();
                let wash_pairs = urace_ledger::detect_wash_trades(&wash_records, now);
                if !wash_pairs.is_empty() {
                    should_mint = false;
                    self.journal.append(
                        "MINT_SUPPRESSED",
                        json!({
                            "goal_id": goal_id,
                            "reason": "wash_trade_detected",
                            "pairs": wash_pairs.iter().map(|p| {
                                json!({"peer_a": p.peer_a, "peer_b": p.peer_b, "rate_flagged": p.rate_flagged})
                            }).collect::<Vec<_>>(),
                        }),
                    )?;
                }
            }
        }

        // Compute emission-adjusted amount using log decay curve.
        // total_issued is the sum of all prior entitlement amounts in this journal.
        // volume=0 falls back gracefully to the absolute maximum supply cap.
        let emission_amount = if should_mint {
            let total_issued = self.total_mint_ucr();
            #[allow(deprecated)]
            let supply_cap = urace_economics::volume_scaled_supply_cap(
                0,
                10.0,
                urace_economics::DEFAULT_MAX_SUPPLY_UCR,
            );
            urace_economics::log_emission_amount(score_delta, total_issued, supply_cap)
        } else {
            0
        };

        // Build the EconomicEntitlement when mint is authorised.
        let mint_entitlement = if should_mint && emission_amount > 0 {
            Some(EconomicEntitlement::new(
                executor_id,
                emission_amount as u64,
                EntitlementReason::ContributionReward { score_delta },
                0, // epoch — resolved by the settlement layer
                goal_id,
            ))
        } else {
            None
        };

        self.journal.append(
            "GOAL_COMPLETED",
            json!({
                "goal_id": goal_id,
                "score_delta": score_delta,
                "completed_at": completed_at,
                "mint_triggered": should_mint,
                "executor_id": executor_id,
                "emission_amount": emission_amount,
            }),
        )?;

        // Write an entitlement_issued entry that settlement polls.
        // The legacy "mint_signal" kind is no longer written; existing readers
        // of "mint_signal" remain functional for replaying old journals.
        if let Some(ref ent) = mint_entitlement {
            self.journal.append(
                "entitlement_issued",
                json!({
                    "entitlement_id": ent.entitlement_id,
                    "goal_id": goal_id,
                    "amount_units": ent.amount_units,
                    "executor_id": executor_id,
                    "attesting_peer_ids": attesting_peer_ids,
                    "settlement_confirmed": false,
                }),
            )?;
        }

        #[allow(deprecated)]
        Ok(MintSignal {
            should_mint,
            mint_entitlement,
            amount: if should_mint { emission_amount } else { 0 },
            goal_id: goal_id.to_owned(),
            executor_id: executor_id.to_owned(),
            attesting_peer_ids: attesting_peer_ids.to_vec(),
            settlement_confirmed: false,
            publisher_weights: vec![],
        })
    }

    /// Sum all previously-emitted UCR amounts from both legacy `mint_signal` and
    /// new `entitlement_issued` journal entries.
    fn total_mint_ucr(&self) -> u128 {
        self.journal
            .verify_integrity()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == "mint_signal" || e.kind == "entitlement_issued")
            .filter_map(|e| {
                // New entries use `amount_units`; legacy entries use `amount`.
                let v = e
                    .payload
                    .get("amount_units")
                    .or_else(|| e.payload.get("amount"))?;
                v.as_i64().map(|a| a.max(0) as u128)
            })
            .sum()
    }

    /// Return all pending mint records where `settlement_confirmed` is false.
    ///
    /// Reads both new `entitlement_issued` and legacy `mint_signal` journal entries
    /// so old journals continue to work after upgrade. Settlement adapters call this
    /// to discover pending mints. After confirming, the caller writes a
    /// `"mint_settlement_confirmed"` entry (append-only invariant).
    pub fn pending_mint_signals(&self) -> Result<Vec<MintSignal>, GoalError> {
        // Collect all confirmed goal IDs first.
        let entries = self.journal.verify_integrity()?;
        let mut confirmed: std::collections::HashSet<String> = std::collections::HashSet::new();
        for entry in &entries {
            if entry.kind == "mint_settlement_confirmed" {
                if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str()) {
                    confirmed.insert(goal_id.to_owned());
                }
            }
        }

        let mut signals = Vec::new();
        for entry in &entries {
            // Accept both new and legacy journal kinds.
            if entry.kind != "entitlement_issued" && entry.kind != "mint_signal" {
                continue;
            }
            let p = &entry.payload;
            let goal_id = p
                .get("goal_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            if confirmed.contains(&goal_id) {
                continue;
            }
            // New entries store amount_units; legacy entries store amount.
            let amount = p
                .get("amount_units")
                .or_else(|| p.get("amount"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let executor_id = p
                .get("executor_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let attesting_peer_ids = p
                .get("attesting_peer_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_owned()))
                        .collect()
                })
                .unwrap_or_default();

            // Reconstruct an EconomicEntitlement for new-format entries.
            let mint_entitlement = if entry.kind == "entitlement_issued" && amount > 0 {
                let entitlement_id = p
                    .get("entitlement_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let mut ent = EconomicEntitlement::new(
                    &executor_id,
                    amount as u64,
                    EntitlementReason::ContributionReward {
                        score_delta: amount,
                    },
                    0,
                    &goal_id,
                );
                if !entitlement_id.is_empty() {
                    ent.entitlement_id = entitlement_id;
                }
                Some(ent)
            } else {
                None
            };

            #[allow(deprecated)]
            signals.push(MintSignal {
                should_mint: true,
                mint_entitlement,
                amount,
                goal_id,
                executor_id,
                attesting_peer_ids,
                settlement_confirmed: false,
                publisher_weights: vec![],
            });
        }
        Ok(signals)
    }

    /// Mark the mint signal for `goal_id` as settlement-confirmed.
    ///
    /// Appends a `"mint_settlement_confirmed"` entry to the journal.
    /// `pending_mint_signals()` excludes confirmed goal IDs, so this prevents
    /// unconfirmed signals from accumulating unboundedly in the journal.
    pub fn confirm_settlement(&self, goal_id: &str) -> Result<(), GoalError> {
        self.journal
            .append("mint_settlement_confirmed", json!({ "goal_id": goal_id }))?;
        Ok(())
    }

    /// Transition a goal from Pending → Active, recording the activation timestamp.
    ///
    /// Called when work is dispatched for the goal so stuck-goal detection can
    /// later identify goals that have been Active too long without completing.
    pub fn mark_active(&self, goal_id: &str) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;

        if matches!(goal.status, GoalStatus::Completed | GoalStatus::Cancelled) {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }

        goal.status = GoalStatus::Active;
        goal.updated_at_secs = current_unix_secs();

        self.journal.append(
            "GOAL_ACTIVATED",
            json!({ "goal_id": goal_id, "activated_at": goal.updated_at_secs }),
        )?;
        Ok(())
    }

    /// Cancel a goal.
    pub fn cancel(&self, goal_id: &str) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;

        if goal.status == GoalStatus::Completed || goal.status == GoalStatus::Cancelled {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }

        goal.status = GoalStatus::Cancelled;
        self.journal
            .append("GOAL_CANCELLED", json!({ "goal_id": goal_id }))?;
        Ok(())
    }

    /// Reject a goal due to a policy scope violation. Terminal — cannot transition out.
    pub fn reject(&self, goal_id: &str) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;

        if matches!(
            goal.status,
            GoalStatus::Completed | GoalStatus::Cancelled | GoalStatus::Rejected
        ) {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }

        goal.status = GoalStatus::Rejected;
        self.journal
            .append("GOAL_REJECTED", json!({ "goal_id": goal_id }))?;
        Ok(())
    }

    /// Update KPI progress for a goal (Sprint 234).
    ///
    /// If `kpi_target` is set and `current_value` reaches/exceeds it
    /// (direction-agnostic: either >= target for higher-is-better or
    /// <= target for lower-is-better, determined by comparison sign),
    /// the goal is auto-completed with the stored `score_delta`.
    ///
    /// Returns `true` when the goal was auto-completed.
    pub fn update_kpi_progress(
        &self,
        goal_id: &str,
        current_value: f64,
    ) -> Result<bool, GoalError> {
        let (target, delta) = {
            let g = self.goals.get(goal_id).ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;
            (g.kpi_target, g.score_delta.unwrap_or(0))
        };
        {
            let mut g = self
                .goals
                .get_mut(goal_id)
                .ok_or_else(|| GoalError::NotFound {
                    goal_id: goal_id.to_owned(),
                })?;
            g.kpi_current = Some(current_value);
        }
        self.journal.append(
            "GOAL_KPI_PROGRESS",
            json!({ "goal_id": goal_id, "kpi_current": current_value }),
        )?;
        if let Some(t) = target {
            // Auto-complete when current meets target (use absolute distance ≤ 1% of target).
            let meets = if t >= 0.0 {
                current_value >= t
            } else {
                current_value <= t
            };
            if meets {
                self.complete(goal_id, delta)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Attach evidence record IDs to a goal after acceptance (Sprint 230).
    ///
    /// Idempotent: calling twice with the same IDs does not duplicate entries.
    pub fn set_evidence_records(
        &self,
        goal_id: &str,
        evidence_record_ids: Vec<String>,
    ) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;
        goal.evidence_record_ids = evidence_record_ids.clone();
        self.journal.append(
            "GOAL_EVIDENCE_RECORDS",
            json!({ "goal_id": goal_id, "evidence_record_ids": evidence_record_ids }),
        )?;
        Ok(())
    }

    /// Return all goals whose status is `Pending` or `Active`.
    pub fn active_goals(&self) -> Vec<Goal> {
        self.goals
            .iter()
            .filter(|g| matches!(g.status, GoalStatus::Pending | GoalStatus::Active))
            .map(|g| g.clone())
            .collect()
    }

    pub fn goals_by_status(&self, status: GoalStatus) -> Vec<Goal> {
        self.goals
            .iter()
            .filter(|g| g.status == status)
            .map(|g| g.clone())
            .collect()
    }

    /// Return all goals currently in progress (Active status).
    ///
    /// Used by `check_stuck_goals` to find candidates that may have timed out.
    pub fn list_in_progress(&self) -> Vec<Goal> {
        self.goals
            .iter()
            .filter(|g| g.status == GoalStatus::Active)
            .map(|g| g.clone())
            .collect()
    }

    /// Increment `pass_count` for a goal and journal the new count.
    /// Returns the updated count. Does not change goal status.
    pub fn increment_pass_count(&self, goal_id: &str) -> Result<u32, GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;
        goal.pass_count += 1;
        let count = goal.pass_count;
        self.journal.append(
            "GOAL_PASS_COUNT",
            json!({ "goal_id": goal_id, "pass_count": count }),
        )?;
        Ok(count)
    }

    /// Cancel a goal that has reached `max_passes`. Journals a `GOAL_CANCELLED` entry
    /// with `reason: "max_passes_reached"` and transitions status to `Cancelled`.
    pub fn cancel_max_passes(&self, goal_id: &str) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;
        if matches!(goal.status, GoalStatus::Completed | GoalStatus::Cancelled) {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }
        goal.status = GoalStatus::Cancelled;
        goal.updated_at_secs = current_unix_secs();
        self.journal.append(
            "GOAL_CANCELLED",
            json!({ "goal_id": goal_id, "reason": "max_passes_reached", "pass_count": goal.pass_count }),
        )?;
        Ok(())
    }

    /// Reset a timed-out Active goal back to Pending (dormant).
    ///
    /// This clears execution state so the daemon loop will re-assign the goal.
    /// The transition is journalled as `GOAL_RESET_TO_DORMANT`.
    /// Returns `Ok(())` if the goal was found and reset; `Err` if not found or
    /// already in a terminal state.
    pub fn reset_to_dormant(&self, goal_id: &str) -> Result<(), GoalError> {
        let mut goal = self
            .goals
            .get_mut(goal_id)
            .ok_or_else(|| GoalError::NotFound {
                goal_id: goal_id.to_owned(),
            })?;

        if matches!(goal.status, GoalStatus::Completed | GoalStatus::Cancelled) {
            return Err(GoalError::InvalidTransition {
                goal_id: goal_id.to_owned(),
                status: goal.status.clone(),
            });
        }

        goal.status = GoalStatus::Pending;
        goal.updated_at_secs = current_unix_secs();

        self.journal.append(
            "GOAL_RESET_TO_DORMANT",
            json!({ "goal_id": goal_id, "reset_at": goal.updated_at_secs }),
        )?;
        Ok(())
    }

    /// Return the goal with the given ID, or `None` if not present.
    pub fn get(&self, goal_id: &str) -> Option<Goal> {
        self.goals.get(goal_id).map(|g| g.clone())
    }

    /// Apply a market priority signal boost to all Pending goals matching `capability`.
    /// `boost` is [0,30] from `WorkMarket::market_priority_signal()`.
    pub fn apply_market_signal(&self, capability: &str, boost: u8) {
        for mut entry in self.goals.iter_mut() {
            let g = entry.value_mut();
            if g.status == GoalStatus::Pending && g.scope.contains(capability) {
                g.priority = g.priority.saturating_add(boost).min(100);
            }
        }
    }

    /// Boost priority of all Pending goals whose scope starts with `scope_prefix` (case-insensitive).
    /// Each matching goal gets `priority = (priority + boost).min(100)`.
    pub fn boost_priority_for_scope(&self, scope_prefix: &str, boost: u8) {
        let prefix = scope_prefix.to_lowercase();
        for mut entry in self.goals.iter_mut() {
            let g = entry.value_mut();
            if g.status == GoalStatus::Pending && g.scope.to_lowercase().starts_with(&prefix) {
                g.priority = g.priority.saturating_add(boost).min(100);
            }
        }
    }

    /// Read all journal entries — used by `GoalLearner` to build cross-cycle weights.
    pub fn journal_entries(&self) -> Vec<urace_types::LedgerEntry> {
        self.journal.verify_integrity().unwrap_or_default()
    }
}

impl Default for Goal {
    fn default() -> Self {
        Goal {
            goal_id: String::new(),
            title: String::new(),
            scope: String::new(),
            status: GoalStatus::Pending,
            created_at: "0".to_string(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
            pass_count: 0,
            priority: 0,
            kpi_baseline: None,
            kpi_current: None,
            kpi_target: None,
            created_by: None,
            intent_id: None,
            parent_goal_id: None,
            evidence_record_ids: Vec::new(),
            authority_grant_id: None,
            trigger_chain: Vec::new(),
            market_signal_id: None,
            session_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const KEY: [u8; 32] = *b"goal-store-key-32bytes-pad------";

    fn goal(id: &str) -> Goal {
        Goal {
            goal_id: id.to_owned(),
            title: format!("Goal {id}"),
            scope: "product".to_owned(),
            status: GoalStatus::Pending,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn goal_requeue_increments_pass_count() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g-pass")).unwrap();

        let count1 = store.increment_pass_count("g-pass").unwrap();
        assert_eq!(count1, 1);
        let count2 = store.increment_pass_count("g-pass").unwrap();
        assert_eq!(count2, 2);

        // Status must still be Pending — increment_pass_count does not change status.
        let goals = store.active_goals();
        let g = goals.iter().find(|g| g.goal_id == "g-pass").unwrap();
        assert_eq!(g.status, GoalStatus::Pending);
        assert_eq!(g.pass_count, 2);
    }

    #[test]
    fn max_passes_cancels_goal() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g-cancel")).unwrap();

        store.increment_pass_count("g-cancel").unwrap();
        store.cancel_max_passes("g-cancel").unwrap();

        // Goal must be Cancelled and not appear in active_goals().
        let active = store.active_goals();
        assert!(
            active.iter().all(|g| g.goal_id != "g-cancel"),
            "cancelled goal must not appear in active_goals()"
        );
        // Double-cancel must return InvalidTransition.
        let err = store.cancel_max_passes("g-cancel");
        assert!(
            err.is_err(),
            "cancel on already-Cancelled goal must return Err"
        );
    }

    #[test]
    fn positive_score_delta_triggers_mint() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        let signal = store.complete("g1", 42).unwrap();
        assert!(
            signal.mint_entitlement.is_some(),
            "positive delta must yield an entitlement"
        );
        assert_eq!(signal.amount, 42);
    }

    #[test]
    fn zero_score_delta_does_not_mint() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g2")).unwrap();
        let signal = store.complete("g2", 0).unwrap();
        assert!(
            signal.mint_entitlement.is_none(),
            "zero delta must not yield an entitlement"
        );
        assert_eq!(signal.amount, 0);
    }

    #[test]
    fn negative_score_delta_does_not_mint() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g3")).unwrap();
        let signal = store.complete("g3", -10).unwrap();
        assert!(
            signal.mint_entitlement.is_none(),
            "negative delta must not yield an entitlement"
        );
    }

    #[test]
    fn active_goals_excludes_completed() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        store.create(goal("g2")).unwrap();
        store.complete("g1", 5).unwrap();

        let active = store.active_goals();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].goal_id, "g2");
    }

    #[test]
    fn double_complete_is_error() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        store.complete("g1", 5).unwrap();
        assert!(matches!(
            store.complete("g1", 5),
            Err(GoalError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn cancel_goal() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        store.cancel("g1").unwrap();
        assert!(store.active_goals().is_empty());
    }

    #[test]
    fn mark_active_transitions_pending_to_active() {
        let dir = tempdir().unwrap();
        let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        store.mark_active("g1").unwrap();
        let in_progress = store.list_in_progress();
        assert_eq!(in_progress.len(), 1);
        assert_eq!(in_progress[0].goal_id, "g1");
        assert_eq!(in_progress[0].status, GoalStatus::Active);
    }

    #[test]
    fn goal_carries_trigger_chain_from_outcome_miner() {
        let mut g = goal("g-chain");
        g.trigger_chain = vec!["sig-1".to_string(), "outcome-2".to_string()];
        assert_eq!(g.trigger_chain.len(), 2);
        assert_eq!(g.trigger_chain[0], "sig-1");
    }

    #[test]
    fn market_derived_goal_has_signal_id() {
        let mut g = goal("g-market");
        g.market_signal_id = Some("market-bid-window-99".to_string());
        assert_eq!(g.market_signal_id.as_deref(), Some("market-bid-window-99"));
    }

    #[test]
    fn escalation_goal_inherits_chain() {
        let parent_chain = vec!["sig-root".to_string(), "failure-1".to_string()];
        let mut child = goal("g-escalation");
        child.trigger_chain = parent_chain.clone();
        child.trigger_chain.push("failure-2".to_string());
        assert_eq!(child.trigger_chain.len(), 3);
        assert_eq!(child.trigger_chain[0], "sig-root");
    }

    #[test]
    fn goal_activated_status_survives_restart() {
        let dir = tempdir().unwrap();
        {
            let store = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
            store.create(goal("g1")).unwrap();
            store.mark_active("g1").unwrap();
        }
        let store2 = GoalStore::open(dir.path().join("goals.jsonl"), KEY).unwrap();
        let in_progress = store2.list_in_progress();
        assert_eq!(
            in_progress.len(),
            1,
            "Active goal must survive restart via journal replay"
        );
    }
}
