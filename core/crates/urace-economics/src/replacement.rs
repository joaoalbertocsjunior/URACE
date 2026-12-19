//! Feature replacement/challenge protocol.
//!
//! A challenger feature can formally compete with an incumbent over multiple epochs.
//! When the challenger leads for `wins_required` consecutive epochs, the incumbent
//! is eligible for deprecation. This prevents adoption bias from blocking better
//! newcomers.

/// Outcome of a single challenge comparison or the aggregate challenge state.
#[derive(Debug, Clone, PartialEq)]
pub enum ChallengeOutcome {
    /// Challenger score consistently higher over `wins_required` epochs.
    ChallengerWins,
    /// Incumbent is still ahead or tied.
    IncumbentRetains,
    /// Not enough epochs elapsed to reach a verdict.
    Pending,
}

/// A single epoch's comparison result between a challenger and an incumbent.
#[derive(Debug, Clone)]
pub struct ReplacementRecord {
    pub challenger_id: String,
    pub incumbent_id: String,
    pub challenger_score: f64,
    pub incumbent_score: f64,
    pub epoch: u64,
    pub outcome: ChallengeOutcome,
}

/// Registry tracking all active challenges between feature pairs.
pub struct ReplacementRegistry {
    records: Vec<ReplacementRecord>,
    /// Consecutive epochs the challenger must lead before `ChallengerWins` is declared.
    wins_required: u32,
}

impl ReplacementRegistry {
    pub fn new(wins_required: u32) -> Self {
        Self {
            records: Vec::new(),
            wins_required,
        }
    }

    /// Record a comparison result for this epoch. Returns the current aggregate outcome.
    pub fn record_epoch(
        &mut self,
        challenger_id: &str,
        incumbent_id: &str,
        challenger_score: f64,
        incumbent_score: f64,
        epoch: u64,
    ) -> ChallengeOutcome {
        let outcome = if challenger_score > incumbent_score {
            // Provisional — will be re-evaluated after insertion.
            ChallengeOutcome::ChallengerWins
        } else {
            ChallengeOutcome::IncumbentRetains
        };

        self.records.push(ReplacementRecord {
            challenger_id: challenger_id.to_string(),
            incumbent_id: incumbent_id.to_string(),
            challenger_score,
            incumbent_score,
            epoch,
            outcome,
        });

        // Recompute and update the stored outcome for the new record.
        let final_outcome = self.compute_outcome(challenger_id, incumbent_id);
        if let Some(last) = self.records.last_mut() {
            last.outcome = final_outcome.clone();
        }
        final_outcome
    }

    /// Returns `true` when the challenger has led for `wins_required` consecutive epochs.
    pub fn should_deprecate_incumbent(&self, challenger_id: &str, incumbent_id: &str) -> bool {
        self.compute_outcome(challenger_id, incumbent_id) == ChallengeOutcome::ChallengerWins
    }

    /// Returns the current aggregate outcome for a (challenger, incumbent) pair, if any
    /// records exist for that pair.
    pub fn comparative_score(
        &self,
        feature_a: &str,
        feature_b: &str,
    ) -> Option<ChallengeOutcome> {
        let has_records = self.records.iter().any(|r| {
            (r.challenger_id == feature_a && r.incumbent_id == feature_b)
                || (r.challenger_id == feature_b && r.incumbent_id == feature_a)
        });
        if !has_records {
            return None;
        }
        // Normalise so that feature_a is always treated as challenger.
        Some(self.compute_outcome(feature_a, feature_b))
    }

    // ── private ──────────────────────────────────────────────────────────────

    fn compute_outcome(&self, challenger_id: &str, incumbent_id: &str) -> ChallengeOutcome {
        // Collect epochs where challenger led, in insertion order.
        let pair_records: Vec<&ReplacementRecord> = self
            .records
            .iter()
            .filter(|r| r.challenger_id == challenger_id && r.incumbent_id == incumbent_id)
            .collect();

        if pair_records.is_empty() {
            return ChallengeOutcome::Pending;
        }

        // Count the longest consecutive run of challenger-leads from the *end*.
        let consecutive = pair_records
            .iter()
            .rev()
            .take_while(|r| r.challenger_score > r.incumbent_score)
            .count() as u32;

        if consecutive >= self.wins_required {
            ChallengeOutcome::ChallengerWins
        } else if pair_records.len() < self.wins_required as usize {
            ChallengeOutcome::Pending
        } else {
            ChallengeOutcome::IncumbentRetains
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_challenger_wins_after_n_epochs() {
        let mut reg = ReplacementRegistry::new(3);
        // Challenger leads in all 3 epochs.
        reg.record_epoch("challenger", "incumbent", 0.9, 0.5, 1);
        reg.record_epoch("challenger", "incumbent", 0.85, 0.6, 2);
        let outcome = reg.record_epoch("challenger", "incumbent", 0.95, 0.4, 3);
        assert_eq!(outcome, ChallengeOutcome::ChallengerWins);
        assert!(reg.should_deprecate_incumbent("challenger", "incumbent"));
    }

    #[test]
    fn test_incumbent_retains_when_ahead() {
        let mut reg = ReplacementRegistry::new(3);
        // Challenger leads twice but then incumbent takes back the lead.
        reg.record_epoch("challenger", "incumbent", 0.9, 0.5, 1);
        reg.record_epoch("challenger", "incumbent", 0.9, 0.5, 2);
        let outcome = reg.record_epoch("challenger", "incumbent", 0.4, 0.9, 3);
        assert_eq!(outcome, ChallengeOutcome::IncumbentRetains);
        assert!(!reg.should_deprecate_incumbent("challenger", "incumbent"));
    }

    #[test]
    fn test_pending_before_threshold() {
        let mut reg = ReplacementRegistry::new(3);
        // Only 1 epoch recorded — cannot decide yet.
        let outcome = reg.record_epoch("challenger", "incumbent", 0.9, 0.5, 1);
        assert_eq!(outcome, ChallengeOutcome::Pending);
    }

    #[test]
    fn comparative_score_returns_none_for_unknown_pair() {
        let reg = ReplacementRegistry::new(3);
        assert!(reg.comparative_score("a", "b").is_none());
    }

    #[test]
    fn comparative_score_returns_some_after_recording() {
        let mut reg = ReplacementRegistry::new(3);
        reg.record_epoch("a", "b", 0.9, 0.5, 1);
        assert!(reg.comparative_score("a", "b").is_some());
    }
}
