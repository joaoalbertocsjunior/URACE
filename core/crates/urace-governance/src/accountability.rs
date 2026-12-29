//! Retrospective slashing for yes-voters on reverted proposals.

/// Maximum epochs after original vote for retrospective slashing to apply.
pub const ACCOUNTABILITY_WINDOW_EPOCHS: u64 = 72;

const BASE_SLASH_FRACTION: f64 = 0.05;
const MAX_SLASH_FRACTION: f64 = 0.25;

#[derive(Debug, Clone)]
pub struct YesVoterRecord {
    pub peer_id: String,
    pub voting_power: f64,
    pub voted_at_epoch: u64,
}

#[derive(Debug, Clone)]
pub struct SlashOutcome {
    pub peer_id: String,
    pub slash_fraction: f64,
    pub within_window: bool,
}

/// Returns `None` if `revert_epoch - original_epoch > ACCOUNTABILITY_WINDOW_EPOCHS`.
pub fn slash_yes_voters_on_revert(
    yes_voters: &[YesVoterRecord],
    revert_epoch: u64,
    original_epoch: u64,
) -> Option<Vec<SlashOutcome>> {
    if revert_epoch.saturating_sub(original_epoch) > ACCOUNTABILITY_WINDOW_EPOCHS {
        return None;
    }
    Some(
        yes_voters
            .iter()
            .map(|v| {
                let power_fraction = (v.voting_power / 1_000_000.0).min(1.0);
                let fraction = (BASE_SLASH_FRACTION + power_fraction * MAX_SLASH_FRACTION)
                    .min(MAX_SLASH_FRACTION);
                SlashOutcome {
                    peer_id: v.peer_id.clone(),
                    slash_fraction: fraction,
                    within_window: true,
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_window_returns_none() {
        let voters = vec![YesVoterRecord {
            peer_id: "v1".into(),
            voting_power: 1000.0,
            voted_at_epoch: 0,
        }];
        assert!(slash_yes_voters_on_revert(&voters, 73, 0).is_none());
    }

    #[test]
    fn inside_window_returns_outcomes() {
        let voters = vec![YesVoterRecord {
            peer_id: "v1".into(),
            voting_power: 500_000.0,
            voted_at_epoch: 0,
        }];
        let outcomes = slash_yes_voters_on_revert(&voters, 10, 0).unwrap();
        assert_eq!(outcomes.len(), 1);
        assert!(outcomes[0].slash_fraction >= 0.05);
        assert!(outcomes[0].slash_fraction <= 0.25);
    }

    #[test]
    fn at_window_boundary_is_included() {
        let voters = vec![YesVoterRecord {
            peer_id: "v1".into(),
            voting_power: 1000.0,
            voted_at_epoch: 0,
        }];
        assert!(slash_yes_voters_on_revert(&voters, 72, 0).is_some());
    }
}
