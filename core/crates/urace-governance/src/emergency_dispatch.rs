use urace_schema::emergency_vote::{
    AUTO_PROPOSER_ID, EmergencyAction, EmergencyProposal, EmergencyProposalKind,
};
use uuid::Uuid;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PauseError {
    #[error("already paused")]
    AlreadyPaused,
    #[error("not paused")]
    NotPaused,
}

pub trait TreasuryPauseHook {
    fn pause(&mut self) -> Result<(), PauseError>;
    fn unpause(&mut self) -> Result<(), PauseError>;
    fn is_paused(&self) -> bool;
}

pub struct StubTreasuryPauseHook {
    paused: bool,
}

impl StubTreasuryPauseHook {
    pub fn new() -> Self { Self { paused: false } }
}

impl Default for StubTreasuryPauseHook {
    fn default() -> Self { Self::new() }
}

impl TreasuryPauseHook for StubTreasuryPauseHook {
    fn pause(&mut self) -> Result<(), PauseError> {
        if self.paused { return Err(PauseError::AlreadyPaused); }
        self.paused = true;
        Ok(())
    }
    fn unpause(&mut self) -> Result<(), PauseError> {
        if !self.paused { return Err(PauseError::NotPaused); }
        self.paused = false;
        Ok(())
    }
    fn is_paused(&self) -> bool { self.paused }
}

#[derive(Debug, thiserror::Error)]
pub enum DispatchError {
    #[error("proposal {0} not found")]
    ProposalNotFound(String),
    #[error("pause failed: {0}")]
    PauseFailed(#[from] PauseError),
}

pub struct EmergencyDispatcher<P: TreasuryPauseHook> {
    proposals: Vec<EmergencyProposal>,
    pause_hook: P,
    mint_frozen: bool,
}

impl<P: TreasuryPauseHook> EmergencyDispatcher<P> {
    pub fn new(pause_hook: P) -> Self {
        Self { proposals: Vec::new(), pause_hook, mint_frozen: false }
    }

    /// Called from the runtime when `TreasuryBreaker::record_epoch` returns true.
    /// Creates a `FreezeMinting` proposal under `AUTO_PROPOSER_ID` and returns its id.
    pub fn on_breaker_trip(&mut self, breaker_id: &str, current_epoch: u64) -> String {
        let proposal_id = Uuid::new_v4().to_string();
        let proposal = EmergencyProposal::new_auto(
            proposal_id.clone(),
            EmergencyAction::FreezeMinting,
            current_epoch,
            AUTO_PROPOSER_ID,
            breaker_id,
        );
        self.proposals.push(proposal);
        proposal_id
    }

    /// Called when a proposal reaches weighted quorum.
    pub fn on_proposal_passed(&mut self, proposal_id: &str) -> Result<(), DispatchError> {
        let pos = self
            .proposals
            .iter()
            .position(|p| p.proposal_id == proposal_id)
            .ok_or_else(|| DispatchError::ProposalNotFound(proposal_id.to_owned()))?;
        let action = self.proposals[pos].action.clone();
        match action {
            EmergencyAction::FreezeMinting => {
                self.mint_frozen = true;
            }
            EmergencyAction::HaltProtocol => {
                self.pause_hook.pause()?;
            }
            EmergencyAction::QuarantinePeerList { .. }
            | EmergencyAction::RollbackParameter { .. } => {
                // existing paths — no-op here, handled by governance layer
            }
        }
        Ok(())
    }

    pub fn is_mint_frozen(&self) -> bool { self.mint_frozen }
    pub fn pause_hook(&self) -> &P { &self.pause_hook }
    pub fn proposals(&self) -> &[EmergencyProposal] { &self.proposals }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_schema::emergency_vote::EmergencyAction;

    fn make_dispatcher() -> EmergencyDispatcher<StubTreasuryPauseHook> {
        EmergencyDispatcher::new(StubTreasuryPauseHook::new())
    }

    #[test]
    fn on_breaker_trip_creates_freeze_proposal() {
        let mut d = make_dispatcher();
        let proposal_id = d.on_breaker_trip("breaker-1", 10);
        let p = d.proposals().iter().find(|p| p.proposal_id == proposal_id).unwrap();
        assert_eq!(p.action, EmergencyAction::FreezeMinting);
        assert_eq!(p.proposer_id, AUTO_PROPOSER_ID);
        assert!(matches!(p.kind, EmergencyProposalKind::AutomaticFromBreaker { .. }));
    }

    #[test]
    fn on_halt_proposal_passed_pauses_hook() {
        let mut d = make_dispatcher();
        let proposal_id = Uuid::new_v4().to_string();
        d.proposals.push(EmergencyProposal::new_auto(
            proposal_id.clone(),
            EmergencyAction::HaltProtocol,
            0,
            AUTO_PROPOSER_ID,
            "breaker-2",
        ));
        d.on_proposal_passed(&proposal_id).unwrap();
        assert!(d.pause_hook().is_paused());
        assert!(!d.is_mint_frozen()); // HaltProtocol does NOT freeze minting
    }

    #[test]
    fn on_freeze_proposal_passed_sets_mint_frozen() {
        let mut d = make_dispatcher();
        let proposal_id = d.on_breaker_trip("breaker-3", 5);
        assert!(!d.is_mint_frozen());
        d.on_proposal_passed(&proposal_id).unwrap();
        assert!(d.is_mint_frozen());
        assert!(!d.pause_hook().is_paused()); // FreezeMinting does NOT pause
    }

    #[test]
    fn proposal_not_found_errors() {
        let mut d = make_dispatcher();
        let result = d.on_proposal_passed("nonexistent-id");
        assert!(matches!(result, Err(DispatchError::ProposalNotFound(_))));
    }

    #[test]
    fn quarantine_proposal_passed_is_no_op_in_dispatcher() {
        let mut d = make_dispatcher();
        let proposal_id = Uuid::new_v4().to_string();
        d.proposals.push(EmergencyProposal::new_auto(
            proposal_id.clone(),
            EmergencyAction::QuarantinePeerList { peers: vec!["peer-x".to_owned()] },
            0,
            "governance",
            "n/a",
        ));
        d.on_proposal_passed(&proposal_id).unwrap(); // must not error
        assert!(!d.is_mint_frozen());
        assert!(!d.pause_hook().is_paused());
    }
}
