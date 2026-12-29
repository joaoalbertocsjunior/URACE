//! Peer reputation — scoring, trust weights, federation discount.
//!
//! Ported from `ledger_reputation.py`.
//!
//! # Design
//! Reputation is append-only: every update is a `ReputationEntry` written to a
//! `Journal`. The current score for a peer is the sum of all deltas in the log —
//! no mutable state is kept separately.
//!
//! # Cross-network discount
//! `discount(score, factor)` computes a discounted reputation score for
//! federation cross-network comparisons (lower trust → lower weight).

use crate::journal::{Journal, JournalError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use thiserror::Error;

/// Maximum achievable reputation score per peer (prevents unbounded growth).
pub const MAX_REPUTATION_SCORE: f64 = 10_000.0;

/// Reputation ejection threshold — peers at or below this score are flagged for removal.
pub const REPUTATION_EJECTION_THRESHOLD: f64 = -500.0;

/// Interval between automatic reputation decay cycles (7 days).
pub const REPUTATION_DECAY_INTERVAL_SECS: u64 = 604_800;

/// A single reputation update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReputationEntry {
    pub peer_id: String,
    /// Signed delta — positive = reputation gain, negative = penalty.
    pub delta: f64,
    pub reason: String,
    pub at: String,
    /// M02 — optional key_id binding; when set, this update is tied to a
    /// specific signing key (prevents score transfer across key rotations).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
}

#[derive(Debug, Error)]
pub enum ReputationError {
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
}

/// Append-only reputation store backed by a `Journal`.
pub struct ReputationStore {
    journal: Journal,
}

impl ReputationStore {
    /// Open (or create) a reputation store at `path`.
    pub fn open(path: impl AsRef<Path>, hmac_key: [u8; 32]) -> Result<Self, ReputationError> {
        let journal = Journal::open(path, hmac_key)?;
        Ok(ReputationStore { journal })
    }

    /// Append a reputation delta for `peer_id`.
    pub fn update(
        &self,
        peer_id: impl Into<String>,
        delta: f64,
        reason: impl Into<String>,
    ) -> Result<ReputationEntry, ReputationError> {
        self.update_with_key(peer_id, delta, reason, None)
    }

    /// M02 — Append a key-bound reputation delta for `peer_id`.
    ///
    /// When `key_id` is `Some`, the entry is bound to that signing key.
    /// Callers should supply the peer's current active key so that reputation
    /// cannot be transferred across key rotations.
    pub fn update_with_key(
        &self,
        peer_id: impl Into<String>,
        delta: f64,
        reason: impl Into<String>,
        key_id: Option<String>,
    ) -> Result<ReputationEntry, ReputationError> {
        let peer_id = peer_id.into();
        let reason = reason.into();
        let at = now_iso();
        let mut payload = json!({
            "peer_id": peer_id,
            "delta": delta,
            "reason": reason,
            "at": at,
        });
        if let Some(ref k) = key_id {
            payload["key_id"] = serde_json::Value::String(k.clone());
        }
        self.journal.append("REPUTATION_DELTA", payload)?;
        Ok(ReputationEntry {
            peer_id,
            delta,
            reason,
            at,
            key_id,
        })
    }

    /// Apply a collateral-weighted reputation delta for `peer_id`.
    ///
    /// The effective delta is scaled by the endorser's collateral as a fraction
    /// of `reference_collateral_ucr`. This prevents Sybil peers with zero
    /// collateral from multiplying endorsements at full weight.
    ///
    /// `weight = clamp(endorser_collateral_ucr / reference_collateral_ucr, 0, 1)`
    ///
    /// When `reference_collateral_ucr == 0`, the full delta is applied
    /// (no collateral requirement active).
    pub fn update_weighted(
        &self,
        peer_id: impl Into<String>,
        raw_delta: f64,
        reason: impl Into<String>,
        endorser_collateral_ucr: u128,
        reference_collateral_ucr: u128,
    ) -> Result<ReputationEntry, ReputationError> {
        let weight = if reference_collateral_ucr == 0 {
            1.0
        } else {
            (endorser_collateral_ucr as f64 / reference_collateral_ucr as f64).clamp(0.0, 1.0)
        };
        let effective_delta = raw_delta * weight;
        self.update(peer_id, effective_delta, reason)
    }

    /// Compute the current reputation score for `peer_id` as the sum of all deltas.
    pub fn score(&self, peer_id: &str) -> Result<f64, ReputationError> {
        let entries = self.journal.verify_integrity()?;
        let total = entries
            .iter()
            .filter(|e| e.kind == "REPUTATION_DELTA")
            .filter_map(|e| {
                let pid = e.payload.get("peer_id")?.as_str()?;
                if pid == peer_id {
                    e.payload.get("delta")?.as_f64()
                } else {
                    None
                }
            })
            .sum();
        Ok(total)
    }

    /// All entries for a peer (in journal order).
    pub fn entries_for(&self, peer_id: &str) -> Result<Vec<ReputationEntry>, ReputationError> {
        let rows = self.journal.verify_integrity()?;
        let out = rows
            .into_iter()
            .filter(|e| e.kind == "REPUTATION_DELTA")
            .filter_map(|e| {
                let pid = e.payload.get("peer_id")?.as_str()?;
                if pid != peer_id {
                    return None;
                }
                Some(ReputationEntry {
                    peer_id: pid.to_owned(),
                    delta: e.payload.get("delta")?.as_f64()?,
                    reason: e.payload.get("reason")?.as_str().unwrap_or("").to_owned(),
                    at: e.payload.get("at")?.as_str().unwrap_or("").to_owned(),
                    key_id: e
                        .payload
                        .get("key_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_owned()),
                })
            })
            .collect();
        Ok(out)
    }

    /// All known peer IDs with at least one reputation entry.
    pub fn all_peers(&self) -> Result<Vec<String>, ReputationError> {
        let rows = self.journal.verify_integrity()?;
        let mut peers: std::collections::HashSet<String> = std::collections::HashSet::new();
        for e in &rows {
            if e.kind == "REPUTATION_DELTA" {
                if let Some(pid) = e.payload.get("peer_id").and_then(|v| v.as_str()) {
                    peers.insert(pid.to_owned());
                }
            }
        }
        let mut v: Vec<String> = peers.into_iter().collect();
        v.sort();
        Ok(v)
    }

    /// Update a peer's reputation after a task outcome.
    ///
    /// `accepted = true` → positive delta (`+score_delta`).
    /// `accepted = false` → negative delta (`-score_delta.abs()`).
    pub fn update_reputation_from_outcome(
        &self,
        peer_id: &str,
        accepted: bool,
        score_delta: f64,
    ) -> Result<ReputationEntry, ReputationError> {
        let (delta, reason) = if accepted {
            (score_delta.abs(), "task_accepted")
        } else {
            (-score_delta.abs(), "task_rejected")
        };
        self.update(peer_id, delta, reason)
    }

    /// Like `update_reputation_from_outcome` but includes `goal_id` in the JSONL payload.
    pub fn update_reputation_from_outcome_for_goal(
        &self,
        peer_id: &str,
        accepted: bool,
        score_delta: f64,
        goal_id: &str,
    ) -> Result<ReputationEntry, ReputationError> {
        let (delta, reason) = if accepted {
            (score_delta.abs(), "task_accepted")
        } else {
            (-score_delta.abs(), "task_rejected")
        };
        let peer_id = peer_id.to_string();
        let reason = reason.to_string();
        let at = now_iso();
        let payload = serde_json::json!({
            "peer_id": peer_id,
            "delta": delta,
            "reason": reason,
            "goal_id": goal_id,
            "at": at,
        });
        self.journal.append("REPUTATION_DELTA", payload)?;
        Ok(ReputationEntry {
            peer_id,
            delta,
            reason,
            at,
            key_id: None,
        })
    }

    /// Boost reputation for a peer that completed an on-chain UCR transfer.
    /// A confirmed on-chain transfer is treated as strong evidence of good-faith operation.
    pub fn update_reputation_from_onchain_transfer(
        &self,
        peer_id: &str,
        amount_ucr: u64,
    ) -> Result<ReputationEntry, ReputationError> {
        // Score boost is proportional to transfer size; capped at 10.0 to avoid runaway.
        let boost = (amount_ucr as f64 / 1_000_000.0).min(10.0).max(0.1);
        self.update(peer_id, boost, "onchain_transfer")
    }

    /// Returns the top `n` peers ordered by descending reputation score.
    ///
    /// Each entry is `(peer_id, score, accepted_count, rejected_count)`.
    pub fn top_n_peers(&self, n: usize) -> Result<Vec<PeerReputationSummary>, ReputationError> {
        let all = self.all_peers()?;
        let rows = self.journal.verify_integrity()?;

        let mut summaries: Vec<PeerReputationSummary> = all
            .iter()
            .map(|pid| {
                let mut score = 0.0f64;
                let mut accepted = 0u64;
                let mut rejected = 0u64;
                for e in &rows {
                    if e.kind != "REPUTATION_DELTA" {
                        continue;
                    }
                    if e.payload.get("peer_id").and_then(|v| v.as_str()) != Some(pid.as_str()) {
                        continue;
                    }
                    if let Some(d) = e.payload.get("delta").and_then(|v| v.as_f64()) {
                        score += d;
                        if d > 0.0 {
                            accepted += 1;
                        } else if d < 0.0 {
                            rejected += 1;
                        }
                    }
                }
                PeerReputationSummary {
                    peer_id: pid.clone(),
                    score,
                    accepted,
                    rejected,
                }
            })
            .collect();

        summaries.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        summaries.truncate(n);
        Ok(summaries)
    }
}

/// Summary of a peer's reputation for display in `urace status --network`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PeerReputationSummary {
    pub peer_id: String,
    pub score: f64,
    pub accepted: u64,
    pub rejected: u64,
}

// ---------------------------------------------------------------------------
// M13 — Reputation decay
// ---------------------------------------------------------------------------

/// Default fraction of the current score removed per daemon cycle (1 %).
pub const DEFAULT_DECAY_RATE: f64 = 0.01;

impl ReputationStore {
    /// Append a negative delta equal to `decay_rate × current_score` for
    /// `peer_id`.
    ///
    /// Returns the appended `ReputationEntry`, or `None` if the peer's score
    /// is already ≤ 0 or the computed decay is negligibly small (< 1e-9).
    pub fn apply_decay(
        &self,
        peer_id: &str,
        decay_rate: f64,
    ) -> Result<Option<ReputationEntry>, ReputationError> {
        let current = self.score(peer_id)?;
        if current <= 0.0 {
            return Ok(None);
        }
        let decay_amount = current * decay_rate.abs();
        if decay_amount < 1e-9 {
            return Ok(None);
        }
        let entry = self.update(peer_id, -decay_amount, "decay")?;
        Ok(Some(entry))
    }

    /// Apply decay to every peer with a positive score.
    ///
    /// Returns the number of peers whose score was reduced.
    pub fn apply_decay_all(&self, decay_rate: f64) -> Result<usize, ReputationError> {
        let peers = self.all_peers()?;
        let mut count = 0usize;
        for peer_id in &peers {
            if self.apply_decay(peer_id, decay_rate)?.is_some() {
                count += 1;
            }
        }
        Ok(count)
    }
}

// ── M21 — Usage-based reputation credit ──────────────────────────────────────

/// Compute the reputation delta earned for completing `tasks_completed` tasks
/// with an average score of `avg_score` ∈ [0.0, 1.0].
///
/// Returns `tasks_completed × clamp(avg_score, 0, 1) × 0.1`.
/// A perfect task earns 0.1 reputation units.
pub fn usage_reputation_delta(tasks_completed: u64, avg_score: f64) -> f64 {
    tasks_completed as f64 * avg_score.clamp(0.0, 1.0) * 0.1
}

/// Apply a cross-network reputation discount.
///
/// Used for federation cross-network comparisons where the remote network
/// has lower trust than the local network. `factor ∈ [0.0, 1.0]`.
/// Returns `score * factor`, floored at 0.
pub fn discount(score: f64, factor: f64) -> f64 {
    let f = factor.clamp(0.0, 1.0);
    (score * f).max(0.0)
}

// ---------------------------------------------------------------------------
// M01 — Peer reputation genesis
// ---------------------------------------------------------------------------

/// Neutral starting reputation for a new peer (prevents both cold-start bias
/// and sybil bootstrapping with inflated scores).
pub const GENESIS_REPUTATION_SCORE: f64 = 0.5;

/// Record created when a peer first joins — anchors the reputation chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerGenesisRecord {
    pub peer_id: String,
    pub genesis_score: f64,
    pub at_unix: u64,
}

impl PeerGenesisRecord {
    pub fn new(peer_id: impl Into<String>, at_unix: u64) -> Self {
        PeerGenesisRecord {
            peer_id: peer_id.into(),
            genesis_score: GENESIS_REPUTATION_SCORE,
            at_unix,
        }
    }
}

/// Create the initial `ReputationEntry` for a new peer at `GENESIS_REPUTATION_SCORE`.
///
/// The entry has an empty `reason` string and no `key_id`, mirroring what
/// `ReputationStore::update` would produce for a fresh peer.
pub fn bootstrap_reputation(peer_id: &str, at_unix: u64) -> ReputationEntry {
    ReputationEntry {
        peer_id: peer_id.to_owned(),
        delta: GENESIS_REPUTATION_SCORE,
        reason: "genesis".to_owned(),
        at: at_unix.to_string(),
        key_id: None,
    }
}

// ---------------------------------------------------------------------------
// M35 — Reputation laundering guard
// ---------------------------------------------------------------------------

/// A reputation credit transferred between peers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReputationTransfer {
    pub from_peer: String,
    pub to_peer: String,
    pub delta: f64,
    pub at_unix: u64,
}

/// Detection window for reputation laundering cycles (24 hours).
pub const LAUNDERING_CYCLE_WINDOW_SECS: u64 = 86_400;

/// Minimum transfer amount to consider for laundering detection (1% of UNIT).
/// Transfers below this floor are ignored to suppress dust-spam false positives.
pub const LAUNDERING_DUST_FLOOR: f64 = crate::credit_ledger::UNIT as f64 / 100.0;

/// Unified report from the laundering-detection pipeline.
///
/// Combines bilateral cycle detection from `detect_reputation_laundering_bilateral`
/// with N-party collusion rings from `detect_collusion_rings` (wash_trade module).
#[derive(Debug, Clone)]
pub struct LaunderingReport {
    /// Peer IDs involved in bilateral (A↔B) laundering cycles.
    pub bilateral: Vec<String>,
    /// N-party collusion rings (each inner vec is an ordered cycle).
    pub rings: Vec<Vec<String>>,
}

impl LaunderingReport {
    /// Returns `true` only when no bilateral cycles and no rings were detected.
    pub fn is_clean(&self) -> bool {
        self.bilateral.is_empty() && self.rings.is_empty()
    }
}

/// Detect laundering: peer X → peer Y → peer X within `window_secs`.
///
/// Applies an amount floor: transfers where `delta < LAUNDERING_DUST_FLOOR` are
/// ignored to suppress dust-spam false positives.
/// Composes bilateral detection with collusion-ring detection from `wash_trade`
/// and returns a unified `LaunderingReport`.
pub fn detect_reputation_laundering(
    transfers: &[ReputationTransfer],
    window_secs: u64,
) -> LaunderingReport {
    let bilateral = detect_reputation_laundering_bilateral(transfers, window_secs);

    // Convert ReputationTransfer to TransferRecord for collusion-ring detection.
    // We use the latest timestamp as `now_unix` to match the wash-trade convention.
    let now = transfers.iter().map(|t| t.at_unix).max().unwrap_or(0);
    let transfer_records: Vec<crate::wash_trade::TransferRecord> = transfers
        .iter()
        .filter(|t| t.delta.abs() >= LAUNDERING_DUST_FLOOR)
        .map(|t| crate::wash_trade::TransferRecord {
            from_peer: t.from_peer.clone(),
            to_peer: t.to_peer.clone(),
            amount_ucr: t.delta as i64,
            at_unix: t.at_unix,
        })
        .collect();
    let collusion = crate::wash_trade::detect_collusion_rings(&transfer_records, now);
    let rings: Vec<Vec<String>> = collusion.into_iter().map(|r| r.participants).collect();

    LaunderingReport { bilateral, rings }
}

/// Internal bilateral-only detection: peer X → peer Y → peer X within `window_secs`.
///
/// Applies an amount floor: transfers where `delta < LAUNDERING_DUST_FLOOR` are
/// ignored to suppress dust-spam false positives. Returns a sorted, deduplicated
/// list of suspect peer IDs.
fn detect_reputation_laundering_bilateral(
    transfers: &[ReputationTransfer],
    window_secs: u64,
) -> Vec<String> {
    use std::collections::{HashMap, HashSet};

    let now = transfers.iter().map(|t| t.at_unix).max().unwrap_or(0);
    let cutoff = now.saturating_sub(window_secs);

    // Build a set of (from, to) pairs that have at least one above-floor transfer in-window.
    let mut pairs: HashMap<(String, String), bool> = HashMap::new();
    for t in transfers {
        if t.at_unix >= cutoff && t.delta.abs() >= LAUNDERING_DUST_FLOOR {
            pairs.insert((t.from_peer.clone(), t.to_peer.clone()), true);
        }
    }

    let mut suspects: HashSet<String> = HashSet::new();
    for (from, to) in pairs.keys() {
        if pairs.contains_key(&(to.clone(), from.clone())) {
            suspects.insert(from.clone());
            suspects.insert(to.clone());
        }
    }

    let mut v: Vec<String> = suspects.into_iter().collect();
    v.sort();
    v
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| format!("{:.3}", d.as_secs_f64()))
        .unwrap_or_else(|_| "0".to_string())
}

// ── Phase 2: Two-level Karma (Autonolas global + pairwise, Bittensor time-decay) ──────

/// Karma half-life in epochs (days). After 365 epochs, residual karma halves.
pub const KARMA_HALF_LIFE_EPOCHS: u64 = 365;

/// Peers with global karma below this are marked inactive.
pub const KARMA_MIN_FOR_ACTIVE: i64 = -50;

/// Peers at or below this global karma are ejected from the network.
pub const KARMA_EJECTION_THRESHOLD: i64 = -100;

/// Per-peer karma state: current score + epoch of last update (for decay).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KarmaState {
    pub score: i64,
    pub last_update_epoch: u64,
}

impl KarmaState {
    fn new() -> Self {
        KarmaState {
            score: 0,
            last_update_epoch: 0,
        }
    }

    /// Score decayed to `current_epoch` via exponential half-life.
    pub fn decayed_score(&self, current_epoch: u64) -> i64 {
        if self.score == 0 {
            return 0;
        }
        let elapsed = current_epoch.saturating_sub(self.last_update_epoch);
        if elapsed == 0 {
            return self.score;
        }
        let factor = 0.5_f64.powf(elapsed as f64 / KARMA_HALF_LIFE_EPOCHS as f64);
        (self.score as f64 * factor).round() as i64
    }
}

/// Two-level karma ledger: global per-peer and pairwise per-(requester, mech).
///
/// Both levels use Bittensor-style exponential half-life decay so that old
/// negative karma does not permanently exclude peers from the network.
pub struct KarmaLedger {
    global: std::collections::HashMap<String, KarmaState>,
    pairwise: std::collections::HashMap<(String, String), KarmaState>,
    journal: Journal,
}

impl KarmaLedger {
    /// Open (or create) a karma ledger journal at `path`.
    /// Existing entries are replayed to reconstruct in-memory state.
    pub fn open(path: impl AsRef<Path>, hmac_key: [u8; 32]) -> Result<Self, ReputationError> {
        let journal = Journal::open(path, hmac_key)?;
        let mut ledger = KarmaLedger {
            global: std::collections::HashMap::new(),
            pairwise: std::collections::HashMap::new(),
            journal,
        };
        ledger.replay()?;
        Ok(ledger)
    }

    fn replay(&mut self) -> Result<(), ReputationError> {
        let entries = self.journal.verify_integrity().unwrap_or_default();

        // Collect per-key update sequences for decay-aware replay.
        let mut global_seq: std::collections::HashMap<String, Vec<(u64, i64)>> =
            std::collections::HashMap::new();
        let mut pairwise_seq: std::collections::HashMap<(String, String), Vec<(u64, i64)>> =
            std::collections::HashMap::new();

        for e in &entries {
            if e.kind != "KarmaUpdate" {
                continue;
            }
            let peer = match e.payload.get("peer").and_then(|v| v.as_str()) {
                Some(p) => p.to_owned(),
                None => continue,
            };
            let delta = match e.payload.get("delta").and_then(|v| v.as_i64()) {
                Some(d) => d,
                None => continue,
            };
            let epoch = e.payload.get("epoch").and_then(|v| v.as_u64()).unwrap_or(0);
            let pairwise_peer = e
                .payload
                .get("pairwise_peer")
                .and_then(|v| v.as_str())
                .map(|s| s.to_owned());

            if let Some(mech) = pairwise_peer {
                pairwise_seq
                    .entry((peer, mech))
                    .or_default()
                    .push((epoch, delta));
            } else {
                global_seq.entry(peer).or_default().push((epoch, delta));
            }
        }

        for (peer, mut updates) in global_seq {
            updates.sort_by_key(|(e, _)| *e);
            let mut state = KarmaState::new();
            for (epoch, delta) in updates {
                let decayed = state.decayed_score(epoch);
                state.score = decayed.saturating_add(delta);
                state.last_update_epoch = epoch;
            }
            self.global.insert(peer, state);
        }

        for (key, mut updates) in pairwise_seq {
            updates.sort_by_key(|(e, _)| *e);
            let mut state = KarmaState::new();
            for (epoch, delta) in updates {
                let decayed = state.decayed_score(epoch);
                state.score = decayed.saturating_add(delta);
                state.last_update_epoch = epoch;
            }
            self.pairwise.insert(key, state);
        }

        Ok(())
    }

    /// Apply `delta` to the global karma of `peer_id` at `epoch`.
    pub fn update_global(
        &mut self,
        peer_id: &str,
        delta: i64,
        epoch: u64,
    ) -> Result<(), ReputationError> {
        let state = self
            .global
            .entry(peer_id.to_owned())
            .or_insert_with(KarmaState::new);
        let decayed = state.decayed_score(epoch);
        state.score = decayed.saturating_add(delta);
        state.last_update_epoch = epoch;
        self.journal.append(
            "KarmaUpdate",
            serde_json::json!({ "peer": peer_id, "delta": delta, "epoch": epoch }),
        )?;
        Ok(())
    }

    /// Apply `delta` to the pairwise karma of `(requester, mech)` at `epoch`.
    pub fn update_pairwise(
        &mut self,
        requester: &str,
        mech: &str,
        delta: i64,
        epoch: u64,
    ) -> Result<(), ReputationError> {
        let key = (requester.to_owned(), mech.to_owned());
        let state = self.pairwise.entry(key).or_insert_with(KarmaState::new);
        let decayed = state.decayed_score(epoch);
        state.score = decayed.saturating_add(delta);
        state.last_update_epoch = epoch;
        self.journal.append(
            "KarmaUpdate",
            serde_json::json!({
                "peer": requester,
                "delta": delta,
                "epoch": epoch,
                "pairwise_peer": mech,
            }),
        )?;
        Ok(())
    }

    /// Global karma for `peer_id` decayed to `current_epoch`. Returns 0 for unknown peers.
    pub fn effective_global(&self, peer_id: &str, current_epoch: u64) -> i64 {
        self.global
            .get(peer_id)
            .map(|s| s.decayed_score(current_epoch))
            .unwrap_or(0)
    }

    /// Pairwise karma for `(requester, mech)` decayed to `current_epoch`. Returns 0 if unknown.
    pub fn effective_pairwise(&self, requester: &str, mech: &str, current_epoch: u64) -> i64 {
        self.pairwise
            .get(&(requester.to_owned(), mech.to_owned()))
            .map(|s| s.decayed_score(current_epoch))
            .unwrap_or(0)
    }

    /// True if the peer's decayed global karma is ≥ `KARMA_MIN_FOR_ACTIVE`.
    pub fn is_active(&self, peer_id: &str, current_epoch: u64) -> bool {
        self.effective_global(peer_id, current_epoch) >= KARMA_MIN_FOR_ACTIVE
    }

    /// True if the peer's decayed global karma is ≤ `KARMA_EJECTION_THRESHOLD`.
    pub fn should_eject(&self, peer_id: &str, current_epoch: u64) -> bool {
        self.effective_global(peer_id, current_epoch) <= KARMA_EJECTION_THRESHOLD
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const KEY: [u8; 32] = *b"urace-rep-key---32bytes---------";

    fn open(dir: &tempfile::TempDir) -> ReputationStore {
        ReputationStore::open(dir.path().join("rep.jsonl"), KEY).unwrap()
    }

    #[test]
    fn score_starts_at_zero() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        assert_eq!(store.score("unknown-peer").unwrap(), 0.0);
    }

    #[test]
    fn update_accumulates() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-1", 1.5, "quality_pass").unwrap();
        store.update("peer-1", 0.5, "delivery_success").unwrap();
        store.update("peer-1", -0.3, "late_delivery").unwrap();
        let score = store.score("peer-1").unwrap();
        assert!((score - 1.7).abs() < 1e-9, "expected 1.7, got {score}");
    }

    #[test]
    fn scores_are_isolated_per_peer() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-1", 10.0, "great").unwrap();
        store.update("peer-2", 2.0, "ok").unwrap();
        assert!((store.score("peer-1").unwrap() - 10.0).abs() < 1e-9);
        assert!((store.score("peer-2").unwrap() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn entries_for_peer_ordered() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-1", 1.0, "first").unwrap();
        store.update("peer-2", 5.0, "unrelated").unwrap();
        store.update("peer-1", 2.0, "second").unwrap();
        let entries = store.entries_for("peer-1").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].reason, "first");
        assert_eq!(entries[1].reason, "second");
    }

    #[test]
    fn all_peers_returns_sorted() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("zz-peer", 1.0, "r").unwrap();
        store.update("aa-peer", 1.0, "r").unwrap();
        store.update("mm-peer", 1.0, "r").unwrap();
        let peers = store.all_peers().unwrap();
        assert_eq!(peers, vec!["aa-peer", "mm-peer", "zz-peer"]);
    }

    #[test]
    fn negative_score_possible() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-1", -5.0, "penalty").unwrap();
        assert!((store.score("peer-1").unwrap() - (-5.0)).abs() < 1e-9);
    }

    #[test]
    fn discount_applies_factor() {
        assert!((discount(10.0, 0.5) - 5.0).abs() < 1e-9);
        assert!((discount(10.0, 1.0) - 10.0).abs() < 1e-9);
        assert!((discount(10.0, 0.0) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn discount_clamps_factor() {
        // factor > 1 clamped to 1
        assert!((discount(10.0, 2.0) - 10.0).abs() < 1e-9);
        // factor < 0 clamped to 0
        assert!((discount(10.0, -1.0) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn discount_floors_at_zero() {
        // negative score × positive factor → still floored at 0
        assert!((discount(-5.0, 0.5) - 0.0).abs() < 1e-9);
    }

    // M13 — decay tests

    #[test]
    fn decay_reduces_positive_score() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-d", 10.0, "initial").unwrap();
        let entry = store
            .apply_decay("peer-d", DEFAULT_DECAY_RATE)
            .unwrap()
            .expect("should produce a decay entry");
        // decay delta should be –0.1 (1 % of 10.0)
        assert!(
            (entry.delta - (-0.1)).abs() < 1e-9,
            "delta = {}",
            entry.delta
        );
        let score = store.score("peer-d").unwrap();
        // 10.0 – 0.1 = 9.9
        assert!((score - 9.9).abs() < 1e-9, "score = {score}");
    }

    #[test]
    fn decay_no_effect_on_zero() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        // peer with no entries → score 0
        let result = store.apply_decay("peer-e", DEFAULT_DECAY_RATE).unwrap();
        assert!(result.is_none(), "no decay entry expected for zero score");

        // explicitly set to zero via cancelling entries
        store.update("peer-f", 5.0, "up").unwrap();
        store.update("peer-f", -5.0, "down").unwrap();
        let result = store.apply_decay("peer-f", DEFAULT_DECAY_RATE).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn decay_all_applies_to_all_peers() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("alpha", 10.0, "r").unwrap();
        store.update("beta", 20.0, "r").unwrap();
        store.update("gamma", -5.0, "r").unwrap(); // negative — should not decay

        let count = store.apply_decay_all(DEFAULT_DECAY_RATE).unwrap();
        assert_eq!(count, 2, "only alpha and beta have positive scores");

        let s_alpha = store.score("alpha").unwrap();
        let s_beta = store.score("beta").unwrap();
        assert!((s_alpha - 9.9).abs() < 1e-9, "alpha = {s_alpha}");
        assert!((s_beta - 19.8).abs() < 1e-9, "beta = {s_beta}");
    }

    // M02 — key-id binding tests

    #[test]
    fn key_id_bound_entry_stored_and_retrieved() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store
            .update_with_key("peer-k", 5.0, "keyed", Some("key-abc123".to_owned()))
            .unwrap();
        let entries = store.entries_for("peer-k").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key_id, Some("key-abc123".to_owned()));
    }

    #[test]
    fn unkeyed_entry_has_no_key_id() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-nk", 1.0, "plain").unwrap();
        let entries = store.entries_for("peer-nk").unwrap();
        assert_eq!(entries[0].key_id, None);
    }

    // M21 — usage-based reputation delta test

    #[test]
    fn usage_reputation_delta_full_score() {
        let delta = usage_reputation_delta(10, 1.0);
        assert!(
            (delta - 1.0).abs() < 1e-9,
            "10 tasks @ 1.0 = 1.0, got {delta}"
        );
    }

    #[test]
    fn usage_reputation_delta_partial_score() {
        let delta = usage_reputation_delta(5, 0.8);
        assert!(
            (delta - 0.4).abs() < 1e-9,
            "5 tasks @ 0.8 = 0.4, got {delta}"
        );
    }

    #[test]
    fn weighted_update_scales_by_collateral() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        // Endorser has 500 collateral, reference is 1000 → weight = 0.5
        store
            .update_weighted("peer-w", 10.0, "endorsement", 500, 1_000)
            .unwrap();
        let score = store.score("peer-w").unwrap();
        // 10.0 * 0.5 = 5.0
        assert!((score - 5.0).abs() < 1e-9, "expected 5.0, got {score}");
    }

    #[test]
    fn weighted_update_zero_reference_applies_full_delta() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store
            .update_weighted("peer-z", 7.0, "endorsement", 0, 0)
            .unwrap();
        let score = store.score("peer-z").unwrap();
        assert!((score - 7.0).abs() < 1e-9, "expected 7.0, got {score}");
    }

    #[test]
    fn weighted_update_zero_collateral_endorser_gives_zero_delta() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        // Sybil peer with 0 collateral, reference 1000 → weight = 0.0
        store
            .update_weighted("peer-sybil-target", 100.0, "sybil_endorsement", 0, 1_000)
            .unwrap();
        let score = store.score("peer-sybil-target").unwrap();
        assert!(
            (score - 0.0).abs() < 1e-9,
            "sybil endorsement must have zero effect, got {score}"
        );
    }

    #[test]
    fn decay_rate_clamp_uses_abs() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        store.update("peer-g", 10.0, "initial").unwrap();
        // passing a negative rate: abs() is applied, so result is same as +0.1
        let entry = store
            .apply_decay("peer-g", -0.1)
            .unwrap()
            .expect("should decay");
        assert!(
            (entry.delta - (-1.0)).abs() < 1e-9,
            "delta = {}",
            entry.delta
        );
    }

    // M01 — Peer reputation genesis tests

    #[test]
    fn genesis_score_is_neutral() {
        let entry = bootstrap_reputation("new-peer", 1_000);
        assert!(
            (entry.delta - GENESIS_REPUTATION_SCORE).abs() < 1e-9,
            "genesis delta should be GENESIS_REPUTATION_SCORE, got {}",
            entry.delta
        );
    }

    #[test]
    fn genesis_entry_has_no_history() {
        let entry = bootstrap_reputation("fresh-peer", 2_000);
        assert_eq!(entry.peer_id, "fresh-peer");
        assert_eq!(entry.reason, "genesis");
        assert!(entry.key_id.is_none(), "genesis entry must have no key_id");
    }

    #[test]
    fn two_distinct_peers_get_independent_genesis_entries() {
        let e1 = bootstrap_reputation("peer-alpha", 1_000);
        let e2 = bootstrap_reputation("peer-beta", 2_000);
        assert_ne!(e1.peer_id, e2.peer_id);
        // Both start at the same neutral score
        assert!((e1.delta - GENESIS_REPUTATION_SCORE).abs() < 1e-9);
        assert!((e2.delta - GENESIS_REPUTATION_SCORE).abs() < 1e-9);
        // But their timestamps differ
        assert_ne!(e1.at, e2.at);
    }

    #[test]
    fn peer_genesis_record_uses_genesis_score() {
        let rec = PeerGenesisRecord::new("p1", 42_000);
        assert_eq!(rec.peer_id, "p1");
        assert!((rec.genesis_score - GENESIS_REPUTATION_SCORE).abs() < 1e-9);
        assert_eq!(rec.at_unix, 42_000);
    }

    // M35 — Reputation laundering guard tests

    #[test]
    fn laundering_cycle_within_window_flagged() {
        // deltas must be >= LAUNDERING_DUST_FLOOR (= UNIT/100 = 1_000_000.0)
        let transfers = vec![
            ReputationTransfer {
                from_peer: "X".into(),
                to_peer: "Y".into(),
                delta: 2_000_000.0,
                at_unix: 1000,
            },
            ReputationTransfer {
                from_peer: "Y".into(),
                to_peer: "X".into(),
                delta: 2_000_000.0,
                at_unix: 2000,
            },
        ];
        let report = detect_reputation_laundering(&transfers, LAUNDERING_CYCLE_WINDOW_SECS);
        assert!(
            report.bilateral.contains(&"X".to_string()),
            "X should be flagged"
        );
        assert!(
            report.bilateral.contains(&"Y".to_string()),
            "Y should be flagged"
        );
        assert!(!report.is_clean(), "report must be dirty");
    }

    #[test]
    fn one_way_transfer_is_clean() {
        let transfers = vec![ReputationTransfer {
            from_peer: "X".into(),
            to_peer: "Y".into(),
            delta: 2_000_000.0,
            at_unix: 1000,
        }];
        let report = detect_reputation_laundering(&transfers, LAUNDERING_CYCLE_WINDOW_SECS);
        assert!(report.is_clean(), "one-way transfer must not be flagged");
    }

    #[test]
    fn transfers_outside_window_not_flagged() {
        // X→Y at t=0, Y→X at t=100000 (> 86400s window from the latest event at t=100000)
        // But the cutoff is now - window = 100000 - 86400 = 13600
        // X→Y is at t=0, which is < 13600, so outside the window
        let transfers = vec![
            ReputationTransfer {
                from_peer: "X".into(),
                to_peer: "Y".into(),
                delta: 1_000_000.0,
                at_unix: 0,
            },
            ReputationTransfer {
                from_peer: "Y".into(),
                to_peer: "X".into(),
                delta: 900_000.0,
                at_unix: 100_000,
            },
        ];
        let report = detect_reputation_laundering(&transfers, LAUNDERING_CYCLE_WINDOW_SECS);
        // Only Y→X is in the window; X→Y is not, so no cycle detected.
        assert!(report.is_clean(), "stale first leg must not form a cycle");
    }

    #[test]
    fn dust_transfers_below_floor_not_flagged() {
        // delta = 0.5, which is < UNIT/100 = 1_000_000.0 — should be ignored
        let transfers = vec![
            ReputationTransfer {
                from_peer: "X".into(),
                to_peer: "Y".into(),
                delta: 0.5,
                at_unix: 1000,
            },
            ReputationTransfer {
                from_peer: "Y".into(),
                to_peer: "X".into(),
                delta: 0.5,
                at_unix: 2000,
            },
        ];
        let report = detect_reputation_laundering(&transfers, LAUNDERING_CYCLE_WINDOW_SECS);
        assert!(
            report.is_clean(),
            "dust transfers must not trigger laundering detection"
        );
    }

    #[test]
    fn laundering_report_merges_rings() {
        // A→B→C→A ring plus A↔B bilateral (all above floor)
        let transfers = vec![
            ReputationTransfer {
                from_peer: "A".into(),
                to_peer: "B".into(),
                delta: 2_000_000.0,
                at_unix: 1000,
            },
            ReputationTransfer {
                from_peer: "B".into(),
                to_peer: "A".into(),
                delta: 2_000_000.0,
                at_unix: 1500,
            },
            ReputationTransfer {
                from_peer: "B".into(),
                to_peer: "C".into(),
                delta: 2_000_000.0,
                at_unix: 2000,
            },
            ReputationTransfer {
                from_peer: "C".into(),
                to_peer: "A".into(),
                delta: 2_000_000.0,
                at_unix: 2500,
            },
        ];
        let report = detect_reputation_laundering(&transfers, LAUNDERING_CYCLE_WINDOW_SECS);
        assert!(
            !report.bilateral.is_empty(),
            "bilateral cycle must be detected"
        );
        assert!(!report.rings.is_empty(), "collusion ring must be detected");
        assert!(!report.is_clean());
    }

    // ── Phase 2: KarmaLedger tests ────────────────────────────────────────────

    fn karma_journal(dir: &tempfile::TempDir) -> KarmaLedger {
        KarmaLedger::open(dir.path().join("karma.jsonl"), KEY).unwrap()
    }

    #[test]
    fn karma_starts_at_zero() {
        let dir = tempdir().unwrap();
        let ledger = karma_journal(&dir);
        assert_eq!(ledger.effective_global("unknown", 100), 0);
    }

    #[test]
    fn global_update_accumulates() {
        let dir = tempdir().unwrap();
        let mut ledger = karma_journal(&dir);
        ledger.update_global("peer-k", 10, 0).unwrap();
        ledger.update_global("peer-k", 5, 0).unwrap();
        assert_eq!(ledger.effective_global("peer-k", 0), 15);
    }

    #[test]
    fn pairwise_update_isolated_from_global() {
        let dir = tempdir().unwrap();
        let mut ledger = karma_journal(&dir);
        ledger
            .update_pairwise("requester-1", "mech-1", 20, 0)
            .unwrap();
        // global unaffected
        assert_eq!(ledger.effective_global("requester-1", 0), 0);
        // pairwise present
        assert_eq!(ledger.effective_pairwise("requester-1", "mech-1", 0), 20);
    }

    #[test]
    fn karma_ejection_threshold() {
        let dir = tempdir().unwrap();
        let mut ledger = karma_journal(&dir);
        ledger
            .update_global("bad-peer", KARMA_EJECTION_THRESHOLD, 0)
            .unwrap();
        assert!(ledger.should_eject("bad-peer", 0));
        assert!(!ledger.is_active("bad-peer", 0));
    }

    #[test]
    fn karma_is_active_above_threshold() {
        let dir = tempdir().unwrap();
        let mut ledger = karma_journal(&dir);
        ledger.update_global("ok-peer", 10, 0).unwrap();
        assert!(ledger.is_active("ok-peer", 0));
        assert!(!ledger.should_eject("ok-peer", 0));
    }

    #[test]
    fn karma_decays_over_half_life() {
        let dir = tempdir().unwrap();
        let mut ledger = karma_journal(&dir);
        ledger.update_global("decaying-peer", 100, 0).unwrap();
        // After exactly one half-life, score should round to 50.
        let decayed = ledger.effective_global("decaying-peer", KARMA_HALF_LIFE_EPOCHS);
        assert_eq!(
            decayed, 50,
            "score should halve after one half-life, got {decayed}"
        );
    }

    #[test]
    fn karma_persists_across_restart() {
        let dir = tempdir().unwrap();
        {
            let mut ledger = karma_journal(&dir);
            ledger.update_global("persistent-peer", 42, 10).unwrap();
            ledger.update_pairwise("r1", "m1", 7, 10).unwrap();
        }
        // Reopen and replay.
        let ledger2 = karma_journal(&dir);
        assert_eq!(ledger2.effective_global("persistent-peer", 10), 42);
        assert_eq!(ledger2.effective_pairwise("r1", "m1", 10), 7);
    }

    #[test]
    fn reputation_updates_from_task_outcome() {
        let dir = tempdir().unwrap();
        let store = open(&dir);

        let baseline = store.score("peer-live").unwrap();
        assert_eq!(baseline, 0.0);

        // Accepted task → positive delta.
        store
            .update_reputation_from_outcome("peer-live", true, 1.0)
            .unwrap();
        let after_accept = store.score("peer-live").unwrap();
        assert!(
            after_accept > baseline,
            "score must increase after accepted task"
        );

        // Rejected task → negative delta.
        store
            .update_reputation_from_outcome("peer-live", false, 0.5)
            .unwrap();
        let after_reject = store.score("peer-live").unwrap();
        assert!(
            after_reject < after_accept,
            "score must decrease after rejected task"
        );
    }

    #[test]
    fn reputation_update_carries_goal_id() {
        let dir = tempdir().unwrap();
        let store = open(&dir);
        let entry = store
            .update_reputation_from_outcome_for_goal("peer-goal", true, 2.0, "goal-abc")
            .unwrap();
        assert_eq!(entry.peer_id, "peer-goal");
        assert!(entry.delta > 0.0);
    }

    #[test]
    fn top_n_peers_orders_by_score() {
        let dir = tempdir().unwrap();
        let store = open(&dir);

        store.update("peer-a", 3.0, "q").unwrap();
        store.update("peer-b", 1.0, "q").unwrap();
        store.update("peer-c", 5.0, "q").unwrap();

        let top = store.top_n_peers(2).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].peer_id, "peer-c");
        assert_eq!(top[1].peer_id, "peer-a");
    }
}
