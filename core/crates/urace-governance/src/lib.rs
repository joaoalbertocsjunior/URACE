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
pub mod meta_voting_escrow;
pub mod mode_flip;
pub mod voting_escrow;
// Step 4 (Phase 2) — reconciliation engine
pub mod reconciliation;
// Phase 3 — remote peer result type
pub mod peer_result;
// Phase 3 — two-node reconciliation gateway
pub mod peer_reconciliation;
// PR-F — peg change timelock enforcement
pub mod custody_governance;
pub mod epoch_anchor;
pub mod peg_governance;

pub use custody_governance::{
    check_signer_set_timelock, CustodyGovernanceError, CustodySigner, CustodySignerSet,
    SignerSetAction, SignerSetChangeProposal,
};
pub use epoch_anchor::{
    AnchorError, AnchorSource, BitcoinBlockAnchor, DualAnchor, EpochAdvancer, WallClockAnchor,
};
pub use meta_voting_escrow::{
    eligible_voting_power, GovLane, MetaEscrowError, MetaEscrowRegistry, MetaVotingEscrow,
};
pub use mode_flip::{
    compute_join_bond, rep_carry_amount, FrozenRights, ModeFlipDirection, ModeFlipError,
    ModeFlipLedger, ModeFlipRecord,
};
pub use peer_reconciliation::{PeerReconciliationError, PeerReconciliationGateway};
pub use peer_result::PeerResultSubmission;
pub use peg_governance::{check_peg_change_timelock, PegChangeProposal, PegTimelockError};
pub use reconciliation::{
    ReconciliationEngine, ReconciliationError, ReconciliationInput, ReconciliationStage,
    ReconciliationVerdict,
};
pub use voting_escrow::{
    CheckpointRecord, EscrowError, EscrowRegistry, VotingEscrow, CHECKPOINT_INTERVAL_EPOCHS,
    MAX_LOCK_EPOCHS, MIN_LOCK_EPOCHS,
};
pub mod accountability;
pub mod conformance_registry;
pub mod drift_proposal;
pub mod emergency_dispatch;
pub mod governance_dry_run;

pub use drift_proposal::{
    DriftBreakerConfig, DriftBreakerError, DriftBreakerLedger, DriftBreakerReason,
    DriftBreakerTrip, EpochSlashRecord, MAX_SLASH_BPS,
};

pub use conformance_registry::{
    ConformanceCertificate, ConformanceRegistry, ForkId, ForkStanding, RegistryError,
    RegistryEvent, RegressionReport, ReportDigest, CERTIFICATION_REP_BONUS, REGRESSION_BOUNTY_UCR,
};
pub use emergency_dispatch::{
    DispatchError, EmergencyDispatcher, PauseError, StubTreasuryPauseHook, TreasuryPauseHook,
};
pub use governance_dry_run::{
    run_dry_run, DryRunProposal, DryRunReport, ProposalScope, SimulatedVote,
    STANDARD_QUORUM_FRACTION, STANDARD_TIMELOCK_EPOCHS,
};
