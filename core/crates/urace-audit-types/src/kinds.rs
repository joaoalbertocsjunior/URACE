//! Canonical audit event kind taxonomy.
//!
//! Rust port of `audit_kinds.py`.
//! All audit events MUST use a kind from this module — freeform strings are rejected.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, strum_macros::Display)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AuditKind {
    // Authority
    AuthorityDecision,
    AuthorityOverrideAttempt,
    // Identity
    KeyGenerated,
    KeyRotated,
    KeyRevoked,
    // Ledger / financial
    LedgerEntry,
    EscrowCreated,
    EscrowReleased,
    EscrowTimeout,
    // Work market
    WorkBid,
    WorkAssigned,
    WorkCompleted,
    WorkFailed,
    // Goals
    GoalCreated,
    GoalCompleted,
    GoalCancelled,
    GoalReset,
    MintTriggered,
    // Settlement
    SettlementInitiated,
    SettlementCompleted,
    SettlementFailed,
    SettlementDenied,
    P2PPeerCredited,
    // Sources
    SourceAdded,
    SourceRemoved,
    SourceSynced,
    // Upgrade
    CandidateValidated,
    RuntimeActivated,
    // Governance
    PolicyUpdated,
    PolicyViolation,
    // Routing (M03)
    RoutingDecision,
    RoutingRejected,
    // Spec
    SpecCheckPassed,
    SpecCheckFailed,
    // Planning / intent
    PlannerTaskProposed,
    PlannerTaskRejected,
    IntentMismatch,
    // Multi-peer attestation
    AttestContradicted,
    // Generic
    #[strum(to_string = "{0}")]
    Custom(String),
}
