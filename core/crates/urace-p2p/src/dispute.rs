//! N6 — Dispute resolution window + fisherman incentive.
//!
//! Within `dispute_window_epochs` of a claim landing, any peer can open a
//! counter-attestation ("fisherman") with stake. If their challenge is upheld,
//! the original attesters are slashed and the fisherman is rewarded.

use crate::threshold_attestation::SignedAttestation;
use std::collections::HashMap;

/// Configuration for dispute windows.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DisputeConfig {
    /// Epochs after claim acceptance during which a dispute can be opened.
    pub window_epochs: u64,
    /// Minimum challenger stake in UCR base units.
    pub min_challenger_stake: u64,
    /// Fraction of slash rewarded to the winning challenger (percent, 0–100).
    pub reward_pct_of_slash: f32,
}

impl Default for DisputeConfig {
    fn default() -> Self {
        Self {
            window_epochs: 24,
            min_challenger_stake: 10_000_000,
            reward_pct_of_slash: 50.0,
        }
    }
}

/// An open dispute record.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Dispute {
    pub dispute_id: String,
    pub claim_id: String,
    pub challenger: String,
    pub counter_attestation: SignedAttestation,
    /// Challenger's stake held until resolution.
    pub stake_units: u64,
    /// Epoch when the dispute was opened.
    pub opened_at_epoch: u64,
}

/// Outcome of dispute resolution.
#[derive(Debug, Clone)]
pub enum DisputeOutcome {
    /// Challenger wins: original attesters are slashed, challenger rewarded.
    ChallengerWins {
        slash_targets: Vec<String>,
        reward_units: u64,
    },
    /// Challenger loses: their stake is forfeited.
    ChallengerLoses { slash_amount_units: u64 },
}

/// The dispute arena tracks open disputes and resolves them.
#[derive(Default)]
pub struct DisputeArena {
    disputes: HashMap<String, Dispute>,
    resolved: Vec<String>,
}

impl DisputeArena {
    /// Open a new dispute. Returns Err if the window has expired or stake is too low.
    pub fn open(
        &mut self,
        dispute: Dispute,
        config: &DisputeConfig,
        claim_accepted_at_epoch: u64,
        current_epoch: u64,
    ) -> anyhow::Result<()> {
        let window_end = claim_accepted_at_epoch + config.window_epochs;
        anyhow::ensure!(
            current_epoch <= window_end,
            "dispute window closed: epoch {} > {} (accepted at {} + window {})",
            current_epoch,
            window_end,
            claim_accepted_at_epoch,
            config.window_epochs
        );
        anyhow::ensure!(
            dispute.stake_units >= config.min_challenger_stake,
            "challenger stake {} < minimum {}",
            dispute.stake_units,
            config.min_challenger_stake
        );
        anyhow::ensure!(
            !self.disputes.contains_key(&dispute.dispute_id),
            "dispute {} already open",
            dispute.dispute_id
        );
        self.disputes.insert(dispute.dispute_id.clone(), dispute);
        Ok(())
    }

    /// Resolve a dispute with the given outcome.
    pub fn resolve(
        &mut self,
        dispute_id: &str,
        outcome: DisputeOutcome,
    ) -> anyhow::Result<DisputeOutcome> {
        anyhow::ensure!(
            self.disputes.contains_key(dispute_id),
            "dispute {} not found",
            dispute_id
        );
        self.disputes.remove(dispute_id);
        self.resolved.push(dispute_id.to_string());
        Ok(outcome)
    }

    /// How many disputes are currently open.
    pub fn open_count(&self) -> usize {
        self.disputes.len()
    }

    /// Look up an open dispute by ID.
    pub fn get(&self, dispute_id: &str) -> Option<&Dispute> {
        self.disputes.get(dispute_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threshold_attestation::{SignedAttestation, Verdict};

    fn make_dispute(id: &str, claim: &str, epoch: u64) -> Dispute {
        Dispute {
            dispute_id: id.to_string(),
            claim_id: claim.to_string(),
            challenger: "fisherman1".to_string(),
            counter_attestation: SignedAttestation {
                claim_id: claim.to_string(),
                verdict: Verdict::Reject {
                    reason: "diff is broken".into(),
                },
                signature_bytes: vec![0u8; 64],
                signer_indices: vec![0],
            },
            stake_units: 10_000_000,
            opened_at_epoch: epoch,
        }
    }

    #[test]
    fn window_rejects_stale_dispute() {
        let mut arena = DisputeArena::default();
        let config = DisputeConfig::default();
        let d = make_dispute("d1", "c1", 100);
        // Claim accepted at epoch 0, window=24, current=25 → stale
        let result = arena.open(d, &config, 0, 25);
        assert!(result.is_err(), "stale dispute must be rejected");
    }

    #[test]
    fn winning_dispute_produces_slash_targets() {
        let mut arena = DisputeArena::default();
        let config = DisputeConfig::default();
        let d = make_dispute("d2", "c2", 1);
        arena.open(d, &config, 0, 1).unwrap();
        let outcome = arena
            .resolve(
                "d2",
                DisputeOutcome::ChallengerWins {
                    slash_targets: vec!["attester1".into(), "attester2".into()],
                    reward_units: 2_500_000,
                },
            )
            .unwrap();
        assert!(matches!(outcome, DisputeOutcome::ChallengerWins { .. }));
        assert_eq!(arena.open_count(), 0);
    }

    #[test]
    fn losing_dispute_slashes_challenger_stake() {
        let mut arena = DisputeArena::default();
        let config = DisputeConfig::default();
        let d = make_dispute("d3", "c3", 1);
        arena.open(d, &config, 0, 1).unwrap();
        let outcome = arena
            .resolve(
                "d3",
                DisputeOutcome::ChallengerLoses {
                    slash_amount_units: 10_000_000,
                },
            )
            .unwrap();
        assert!(matches!(outcome, DisputeOutcome::ChallengerLoses { .. }));
    }
}
