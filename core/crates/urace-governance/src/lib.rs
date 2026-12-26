//! vUCR voting escrow — Curve Finance veToken adaptation for URACE.
//!
//! # Mechanism
//! Token holders lock UCR for up to `MAX_LOCK_EPOCHS` to receive voting power.
//! Voting power decays linearly from `locked_ucr × (remaining / MAX_LOCK_EPOCHS)`
//! at lock creation to 0 at unlock time (Curve veCRV pattern).
//!
//! # Key invariants
//! - Locked tokens cannot be transferred or used for payments.
//! - Voting power is non-transferable and decays deterministically.
//! - Each address (peer_id) may hold at most one escrow position.
//! - Checkpoints are written weekly (every `CHECKPOINT_INTERVAL_EPOCHS` epochs).
//! - Unlocking returns exactly `locked_ucr` base units to the holder.

pub mod commit_reveal_vote;
pub mod constitutional;
pub mod voting_escrow;
// Step 4 (Phase 2) — reconciliation engine
pub mod reconciliation;
// Phase 3 — remote peer result type
pub mod peer_result;
// Phase 3 — two-node reconciliation gateway
pub mod peer_reconciliation;
// PR-F — peg change timelock enforcement
pub mod peg_governance;
pub mod epoch_anchor;
pub mod custody_governance;

pub use voting_escrow::{
    CheckpointRecord, EscrowError, EscrowRegistry, VotingEscrow, CHECKPOINT_INTERVAL_EPOCHS,
    MAX_LOCK_EPOCHS, MIN_LOCK_EPOCHS,
};
pub use reconciliation::{
    ReconciliationEngine, ReconciliationError, ReconciliationInput, ReconciliationStage,
    ReconciliationVerdict,
};
pub use peer_result::PeerResultSubmission;
pub use peer_reconciliation::{PeerReconciliationError, PeerReconciliationGateway};
pub use peg_governance::{check_peg_change_timelock, PegChangeProposal, PegTimelockError};
pub use epoch_anchor::{
    AnchorError, AnchorSource, BitcoinBlockAnchor, DualAnchor, EpochAdvancer, WallClockAnchor,
};
pub use custody_governance::{
    check_signer_set_timelock, CustodyGovernanceError, CustodySigner, CustodySignerSet,
    SignerSetAction, SignerSetChangeProposal,
};
pub mod accountability;
pub mod emergency_dispatch;
pub mod governance_dry_run;
pub use emergency_dispatch::{
    DispatchError, EmergencyDispatcher, PauseError, StubTreasuryPauseHook, TreasuryPauseHook,
};
pub use governance_dry_run::{
    run_dry_run, DryRunProposal, DryRunReport, ProposalScope, SimulatedVote,
    STANDARD_QUORUM_FRACTION, STANDARD_TIMELOCK_EPOCHS,
};
