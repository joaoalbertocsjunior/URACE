use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ShareClass {
    Genesis,
    Standard,
    Contributor,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EquityVetoBallot {
    pub proposal_id: String,
    pub investor_id: String,
    pub share_class: ShareClass,
    pub shares: u64,
    pub cast_at_unix: u64,
}

pub struct EquityVetoRegistry {
    ballots: HashMap<String, Vec<EquityVetoBallot>>,
}

impl EquityVetoRegistry {
    pub fn new() -> Self {
        Self {
            ballots: HashMap::new(),
        }
    }

    pub fn cast_veto(&mut self, ballot: EquityVetoBallot) {
        self.ballots
            .entry(ballot.proposal_id.clone())
            .or_default()
            .push(ballot);
    }

    /// Returns true if the proposal is blocked by equity veto.
    /// Two-trigger rule:
    ///   1. Total share-weighted vetoes ≥ 20% of outstanding shares, OR
    ///   2. Genesis-class-only vetoes ≥ 33% of outstanding Genesis shares.
    pub fn is_blocked(
        &self,
        proposal_id: &str,
        total_shares: u64,
        total_genesis_shares: u64,
    ) -> bool {
        let Some(bs) = self.ballots.get(proposal_id) else {
            return false;
        };
        let total_veto: u64 = bs.iter().map(|b| b.shares).sum();
        let genesis_veto: u64 = bs
            .iter()
            .filter(|b| b.share_class == ShareClass::Genesis)
            .map(|b| b.shares)
            .sum();
        let share_frac = total_veto as f64 / total_shares.max(1) as f64;
        let genesis_frac = genesis_veto as f64 / total_genesis_shares.max(1) as f64;
        share_frac >= 0.20 || genesis_frac >= 0.33
    }

    /// Returns Ok if the proposal identified by `proposal_id` is NOT blocked.
    pub fn require_ratified(
        &self,
        proposal_id: &str,
        total_shares: u64,
        total_genesis_shares: u64,
    ) -> Result<(), String> {
        if self.is_blocked(proposal_id, total_shares, total_genesis_shares) {
            Err(format!("equity veto blocks proposal {}", proposal_id))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_percent_total_blocks() {
        let mut r = EquityVetoRegistry::new();
        r.cast_veto(EquityVetoBallot {
            proposal_id: "p1".into(),
            investor_id: "inv1".into(),
            share_class: ShareClass::Standard,
            shares: 200, // 200 / 1000 = 20%
            cast_at_unix: 0,
        });
        assert!(r.is_blocked("p1", 1000, 100));
    }

    #[test]
    fn thirty_three_percent_genesis_blocks_alone() {
        let mut r = EquityVetoRegistry::new();
        r.cast_veto(EquityVetoBallot {
            proposal_id: "p2".into(),
            investor_id: "genesis-whale".into(),
            share_class: ShareClass::Genesis,
            shares: 34, // 34 / 100 genesis shares = 34%
            cast_at_unix: 0,
        });
        // Only 34/1000 total shares = 3.4%, but 34/100 genesis = 34%
        assert!(r.is_blocked("p2", 1000, 100));
    }

    #[test]
    fn below_threshold_does_not_block() {
        let mut r = EquityVetoRegistry::new();
        r.cast_veto(EquityVetoBallot {
            proposal_id: "p3".into(),
            investor_id: "small".into(),
            share_class: ShareClass::Standard,
            shares: 10, // 10/1000 = 1%
            cast_at_unix: 0,
        });
        assert!(!r.is_blocked("p3", 1000, 100));
    }
}
