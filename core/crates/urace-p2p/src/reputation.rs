//! N5 — Peer reputation ledger with economic slashing.
//!
//! Reputation score ∈ [0.0, 1.0]. Falls on false attestations / bad gossip.
//! Below slash_threshold → slash sybil-collateral. Below ban_threshold → drop from gossip.
//! Slashes are governance-reversible within slash_appeal_window_epochs.

use std::collections::HashMap;

/// Per-peer reputation record.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PeerRecord {
    pub peer_id: String,
    pub correct_attestations: u64,
    pub false_attestations: u64,
    pub bad_gossip_count: u64,
    /// Current reputation score ∈ [0.0, 1.0].
    pub current_score: f32,
    pub stake_slashed_units: u64,
    pub last_activity_epoch: u64,
}

impl PeerRecord {
    fn new(peer_id: &str, epoch: u64) -> Self {
        Self {
            peer_id: peer_id.to_string(),
            correct_attestations: 0,
            false_attestations: 0,
            bad_gossip_count: 0,
            current_score: 1.0,
            stake_slashed_units: 0,
            last_activity_epoch: epoch,
        }
    }

    /// Recompute score from correctness history.
    fn recompute_score(&mut self) {
        let total = self.correct_attestations + self.false_attestations + self.bad_gossip_count;
        if total == 0 {
            return; // no change without data
        }
        let positive = self.correct_attestations as f32;
        let negative = (self.false_attestations + self.bad_gossip_count) as f32;
        self.current_score = (positive / (positive + negative)).clamp(0.0, 1.0);
    }
}

/// Slash configuration parameters.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SlashParams {
    /// Score below which a slash is triggered (default 0.3).
    pub slash_threshold: f32,
    /// Fraction of stake to slash (percentage, default 25.0).
    pub slash_pct: f32,
    /// Score below which the peer is banned from gossip (default 0.1).
    pub ban_threshold: f32,
    /// Score decay per epoch when inactive (default 0.01).
    pub decay_per_epoch: f32,
    /// Epochs within which a slash can be reversed by governance.
    pub slash_appeal_window_epochs: u64,
}

impl Default for SlashParams {
    fn default() -> Self {
        Self {
            slash_threshold: 0.3,
            slash_pct: 25.0,
            ban_threshold: 0.1,
            decay_per_epoch: 0.01,
            slash_appeal_window_epochs: 48,
        }
    }
}

/// A slash action to be executed by the settlement layer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SlashAction {
    pub peer: String,
    pub amount_units: u64,
    pub reason: String,
    pub appeal_deadline_epoch: u64,
}

/// The in-memory peer reputation ledger.
/// For persistence the caller serializes with serde_json.
#[derive(Default)]
pub struct ReputationLedger {
    records: HashMap<String, PeerRecord>,
    current_epoch: u64,
}

impl ReputationLedger {
    pub fn new(current_epoch: u64) -> Self {
        Self {
            records: HashMap::new(),
            current_epoch,
        }
    }

    /// Advance epoch; apply decay to all inactive peers.
    pub fn advance_epoch(&mut self, params: &SlashParams) {
        self.current_epoch += 1;
        for record in self.records.values_mut() {
            if record.last_activity_epoch < self.current_epoch {
                record.current_score = (record.current_score - params.decay_per_epoch).max(0.0);
            }
        }
    }

    pub fn record_correct(&mut self, peer: &str) {
        let epoch = self.current_epoch;
        let r = self
            .records
            .entry(peer.to_string())
            .or_insert_with(|| PeerRecord::new(peer, epoch));
        r.correct_attestations += 1;
        r.last_activity_epoch = epoch;
        r.recompute_score();
    }

    pub fn record_false(&mut self, peer: &str) {
        let epoch = self.current_epoch;
        let r = self
            .records
            .entry(peer.to_string())
            .or_insert_with(|| PeerRecord::new(peer, epoch));
        r.false_attestations += 1;
        r.last_activity_epoch = epoch;
        r.recompute_score();
    }

    pub fn record_bad_gossip(&mut self, peer: &str) {
        let epoch = self.current_epoch;
        let r = self
            .records
            .entry(peer.to_string())
            .or_insert_with(|| PeerRecord::new(peer, epoch));
        r.bad_gossip_count += 1;
        r.last_activity_epoch = epoch;
        r.recompute_score();
    }

    /// Return reputation score for a peer (1.0 if unseen).
    pub fn score(&self, peer: &str) -> f32 {
        self.records
            .get(peer)
            .map(|r| r.current_score)
            .unwrap_or(1.0)
    }

    /// Returns a SlashAction if the peer's score is below the slash threshold.
    /// The caller must execute the slash via the settlement layer.
    pub fn maybe_slash(
        &mut self,
        peer: &str,
        stake_units: u64,
        params: &SlashParams,
    ) -> Option<SlashAction> {
        let record = self.records.get_mut(peer)?;
        if record.current_score > params.slash_threshold {
            return None;
        }
        let amount = ((params.slash_pct / 100.0) * stake_units as f32) as u64;
        record.stake_slashed_units += amount;
        Some(SlashAction {
            peer: peer.to_string(),
            amount_units: amount,
            reason: format!(
                "reputation score {:.3} below slash threshold {:.3}",
                record.current_score, params.slash_threshold
            ),
            appeal_deadline_epoch: self.current_epoch + params.slash_appeal_window_epochs,
        })
    }

    /// Returns true when the peer should be dropped from gossip subscriptions.
    pub fn is_banned(&self, peer: &str, params: &SlashParams) -> bool {
        self.score(peer) <= params.ban_threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn false_attestation_drops_score() {
        let mut ledger = ReputationLedger::new(0);
        ledger.record_correct("p1");
        ledger.record_correct("p1");
        let before = ledger.score("p1");
        ledger.record_false("p1");
        let after = ledger.score("p1");
        assert!(after < before, "false attestation must lower score");
    }

    #[test]
    fn score_decays_without_activity() {
        let mut ledger = ReputationLedger::new(0);
        ledger.record_correct("p1");
        let params = SlashParams::default();
        ledger.advance_epoch(&params);
        ledger.advance_epoch(&params);
        let after = ledger.score("p1");
        // Starting at 1.0 after 2 epochs of decay should be < 1.0
        assert!(after < 1.0, "score must decay without activity");
    }

    #[test]
    fn score_below_slash_threshold_triggers_slash() {
        let mut ledger = ReputationLedger::new(0);
        // Drive score low
        for _ in 0..10 {
            ledger.record_false("p1");
        }
        let params = SlashParams::default();
        let action = ledger.maybe_slash("p1", 1_000_000, &params);
        assert!(action.is_some(), "below-threshold score must trigger slash");
        let a = action.unwrap();
        assert_eq!(a.amount_units, 250_000, "25% of 1_000_000 = 250_000");
    }

    #[test]
    fn score_below_ban_threshold_removes_from_gossip() {
        let mut ledger = ReputationLedger::new(0);
        // Drive score near zero
        for _ in 0..50 {
            ledger.record_false("p1");
        }
        let params = SlashParams {
            ban_threshold: 0.3,
            ..Default::default()
        };
        assert!(
            ledger.is_banned("p1", &params),
            "very low score must trigger ban"
        );
    }
}
