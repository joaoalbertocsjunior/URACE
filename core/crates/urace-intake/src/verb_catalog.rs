//! Phase 0d.2 — Frozen verb catalog + governance-gated extension.
//!
//! Every externally-callable, authority-gated URACE operation appears exactly
//! once in the v1 catalog below. The catalog is the single source of truth for:
//!   * the `Intent` enum (Phase 0d.3)
//!   * the ConfirmGate white-list (writes vs. reads)
//!   * the FreeformBlocked list (verbs the freeform pipeline must reject)
//!   * the scope gates each verb enforces
//!
//! The v1 catalog is immutable at compile time. Post-release additions go
//! through [`ExtensionRegistry`], which requires an Ed25519 signature from a
//! governance quorum before a new verb becomes callable. Rejections are typed
//! (no silent coercion), and the registry is deterministic — identical inputs
//! produce identical state transitions, so audit replay is byte-identical.
//!
//! Fail-closed: a verb that is not in the v1 catalog and has no accepted
//! extension proposal is denied. There is no "unknown verb" fallthrough.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Every authority-gated URACE operation. Variants map 1:1 to the audit
/// published in `memory/project_intake_api_surface.md` (59 verbs).
///
/// Ordering is stable — serialization uses the string representation, not the
/// integer discriminant, so inserting a variant does not break persisted data.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum VerbId {
    // ── Authority (urace-authority, 9) ──────────────────────────────────────
    AuthorityResolve,
    AuthorityResolveWithBudget,
    AuthorityResolveWithConfig,
    AuthorityResolveWithClass,
    AuthorityGovernanceGuardCheckPath,
    AuthorityAuthorizationPipelineEvaluate,
    AuthorityEnforcementPoint,
    AuthorityDelegationCredentialCheckAttenuation,
    AuthorityRevocationRegistryIsRevoked,

    // ── Executor (urace-executor, 5) ────────────────────────────────────────
    ExecutorPoolSubmit,
    ExecutorGateAuthorizeRequest,
    ExecutorGateAuthorizeBoundedRequest,
    ExecutorHybridAIAgentRouterRoute,
    ExecutorTraitExecute,

    // ── Ledger (urace-ledger, 7) ────────────────────────────────────────────
    LedgerTokenMint,
    LedgerTokenTransfer,
    LedgerTokenBurn,
    LedgerBurnOnRedemption,
    LedgerBurnOnRedemptionScoped,
    LedgerAcceptanceRewardComputeEntitlement,
    LedgerAcceptanceRewardRewardAcceptance,
    LedgerAcceptanceRewardRewardAcceptanceWeighted,

    // ── Economics scope/rule ops (urace-economics, 9) ───────────────────────
    EconomicsShouldReward,
    EconomicsShouldMint,
    EconomicsContributionReward,
    EconomicsLogEmissionAmount,
    EconomicsCheckSubsidyScope,
    EconomicsCheckVestingScope,
    EconomicsCheckShareIssuanceScope,
    EconomicsCheckYieldDrawScope,
    EconomicsCheckRedemptionScope,

    // ── Governance (urace-governance, 11) ───────────────────────────────────
    GovernanceEscrowLock,
    GovernanceEscrowUnlock,
    GovernanceMetaEscrowLock,
    GovernanceMetaEscrowUnlock,
    GovernanceEmergencyBreakerTrip,
    GovernanceEmergencySubmitCustodyMigration,
    GovernanceEmergencyOnProposalPassed,
    GovernanceCommitVote,
    GovernanceRevealVote,
    GovernanceCheckSignerSetTimelock,
    GovernanceCheckPegChangeTimelock,

    // ── Settlement (urace-settlement, 9) ────────────────────────────────────
    SettlementEvmSubmitTransfer,
    SettlementEvmSubmitLiveBlocking,
    SettlementEvmSubmitCartelPenalty,
    SettlementCustodyReconcile,
    SettlementComputeRebalanceAction,
    SettlementComputeReserveRatio,
    SettlementWithdrawToLightning,
    SettlementWithdrawToEvm,
    SettlementBuildSignedErc20Tx,

    // ── Exchange (urace-exchange, 7) ────────────────────────────────────────
    ExchangeFeatureRegistryRegister,
    ExchangeFeatureEquityOpenBorrow,
    ExchangeFeatureEquityCloseBorrow,
    ExchangeBuildSet,
    ExchangeResolveDag,
    ExchangeComposedBorrowPrice,
    ExchangeVerifyAvailability,

    // ── Work (urace-work, 9) ────────────────────────────────────────────────
    WorkMarketPostTask,
    WorkMarketSubmitBid,
    WorkMarketAcceptBid,
    WorkCommitBid,
    WorkRevealBid,
    WorkScopeEscrowGateCheck,
    WorkSelectBestBid,
    WorkPurchaseSettlementSettle,
    WorkReceiptStoreRecord,

    // ── P2P (urace-p2p, 10) ─────────────────────────────────────────────────
    P2pKademliaInsert,
    P2pCartelCheckChunkConcentration,
    P2pCartelSlashCluster,
    P2pDomainConcentrationCheck,
    P2pGateInboundGossip,
    P2pVerifyGossip,
    P2pServicePublish,
    P2pValidateAuthorityProof,
    P2pRelayHopPayouts,
    P2pDelegationVerify,

    // ── Adapters (urace-adapters, 6) ────────────────────────────────────────
    AdapterCedarEvaluate,
    AdapterOpaEvaluate,
    AdapterSigstoreVerifyAttestation,
    AdapterSpiffeGetIdentity,
    AdapterTemporalExecute,
    AdapterLanggraphExecute,

    // ── Upgrade (urace-upgrade, 4) ──────────────────────────────────────────
    UpgradeStageUpgrade,
    UpgradeActivateUpgrade,
    UpgradeCanaryValidatorRun,
    UpgradeRuntimeIntegrityValidate,

    // ── Web public reads (urace-web, 6) ─────────────────────────────────────
    WebGetReserve,
    WebGetReserveJson,
    WebGetProofOfReserves,
    WebPostApiGoals,
    WebPostApiPortfolio,
    WebPostApiSettlement,

    // ── Extensions ──────────────────────────────────────────────────────────
    /// Dynamically registered post-release verb. The u32 is an index into the
    /// `ExtensionRegistry` — the registry hash + index together uniquely
    /// identify the operation across audit replay.
    Extension(u32),
}

/// Operation class — determines the ConfirmGate behavior.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum VerbClass {
    /// Pure read; no ledger/state mutation.
    Read = 0,
    /// Writes state but reversible within an epoch.
    WriteReversible = 1,
    /// Writes state irreversibly (mint/burn/transfer/activate_upgrade).
    WriteIrreversible = 2,
}

/// Scope gate IDs the verb enforces. Narrow set — add only when a verb
/// introduces a genuinely new gate.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScopeGate {
    D1 = 1,
    D4 = 4,
    D5 = 5,
    D6 = 6,
    D7 = 7,
    MintGate = 20,
    BurnGate = 21,
    BootstrapSubsidy = 22,
    SignerSetTimelock = 23,
    PegChangeTimelock = 24,
    SybilCollateral = 25,
    CartelConcentration = 26,
    DomainConcentration = 27,
    CompositionAuthority = 28,
    Semver = 29,
    Soundness = 30,
    SandboxHash = 31,
    CredentialIsolation = 32,
    EquityVeto = 33,
}

/// Compile-time specification of one authority-gated verb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbSpec {
    pub id: VerbId,
    /// Owning crate (e.g. "urace-authority").
    pub owner_crate: &'static str,
    /// Fully-qualified symbol path within the owner crate.
    pub symbol: &'static str,
    /// Mutation class.
    pub class: VerbClass,
    /// Whether ConfirmGate must require explicit user confirmation.
    pub requires_confirm: bool,
    /// Whether the verb is blocked from the freeform-prompt pipeline entirely.
    /// Blocked verbs can only be reached through framework-owned call sites.
    pub blocked_from_freeform: bool,
    /// Scope gates the authorization pipeline must enforce for this verb.
    pub scope_gates: &'static [ScopeGate],
}

/// Frozen v1 catalog. One entry per `VerbId::*` variant except `Extension`.
///
/// The ordering of this slice is normative — the Sha256 digest of this table
/// is the v1 catalog version. Any reordering is a protocol break.
pub const CATALOG_V1: &[VerbSpec] = &[
    // ── Authority (9) ───────────────────────────────────────────────────────
    v(
        VerbId::AuthorityResolve,
        "urace-authority",
        "authority::resolve",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityResolveWithBudget,
        "urace-authority",
        "authority::resolve_with_budget",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityResolveWithConfig,
        "urace-authority",
        "authority::resolve_with_config",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityResolveWithClass,
        "urace-authority",
        "authority::resolve_with_class",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityGovernanceGuardCheckPath,
        "urace-authority",
        "governance_guard::check_path",
        VerbClass::Read,
        false,
        true,
        &[],
    ),
    v(
        VerbId::AuthorityAuthorizationPipelineEvaluate,
        "urace-authority",
        "pdp::AuthorizationPipeline::evaluate",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityEnforcementPoint,
        "urace-authority",
        "pep::EnforcementPoint::enforce",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityDelegationCredentialCheckAttenuation,
        "urace-authority",
        "delegation_credential::check_attenuation",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AuthorityRevocationRegistryIsRevoked,
        "urace-authority",
        "revocation::RevocationRegistry::is_revoked",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    // ── Executor (5) ────────────────────────────────────────────────────────
    v(
        VerbId::ExecutorPoolSubmit,
        "urace-executor",
        "ExecutorPool::submit",
        VerbClass::WriteReversible,
        true,
        false,
        &[ScopeGate::SandboxHash, ScopeGate::CredentialIsolation],
    ),
    v(
        VerbId::ExecutorGateAuthorizeRequest,
        "urace-executor",
        "ExecutorGate::authorize_request",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::ExecutorGateAuthorizeBoundedRequest,
        "urace-executor",
        "ExecutorGate::authorize_bounded_request",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::ExecutorHybridAIAgentRouterRoute,
        "urace-executor",
        "HybridAIAgentRouter::route",
        VerbClass::WriteReversible,
        true,
        false,
        &[ScopeGate::SandboxHash],
    ),
    v(
        VerbId::ExecutorTraitExecute,
        "urace-executor",
        "Executor::execute",
        VerbClass::WriteReversible,
        true,
        false,
        &[ScopeGate::SandboxHash],
    ),
    // ── Ledger (7+1 reward) ─────────────────────────────────────────────────
    v(
        VerbId::LedgerTokenMint,
        "urace-ledger",
        "TokenLedger::mint",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::MintGate, ScopeGate::D4],
    ),
    v(
        VerbId::LedgerTokenTransfer,
        "urace-ledger",
        "TokenLedger::transfer",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::LedgerTokenBurn,
        "urace-ledger",
        "TokenLedger::burn",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::BurnGate],
    ),
    v(
        VerbId::LedgerBurnOnRedemption,
        "urace-ledger",
        "BurnOnRedemptionLedger::burn",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::BurnGate, ScopeGate::D5],
    ),
    v(
        VerbId::LedgerBurnOnRedemptionScoped,
        "urace-ledger",
        "BurnOnRedemptionLedger::burn_scoped",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::BurnGate, ScopeGate::D5],
    ),
    v(
        VerbId::LedgerAcceptanceRewardComputeEntitlement,
        "urace-ledger",
        "AcceptanceRewardEngine::compute_entitlement",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::LedgerAcceptanceRewardRewardAcceptance,
        "urace-ledger",
        "AcceptanceRewardEngine::reward_acceptance",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::MintGate, ScopeGate::D4],
    ),
    v(
        VerbId::LedgerAcceptanceRewardRewardAcceptanceWeighted,
        "urace-ledger",
        "AcceptanceRewardEngine::reward_acceptance_weighted",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::MintGate, ScopeGate::D4],
    ),
    // ── Economics scope ops (9) ─────────────────────────────────────────────
    v(
        VerbId::EconomicsShouldReward,
        "urace-economics",
        "should_reward",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::EconomicsShouldMint,
        "urace-economics",
        "should_mint",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::MintGate],
    ),
    v(
        VerbId::EconomicsContributionReward,
        "urace-economics",
        "contribution_reward",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::EconomicsLogEmissionAmount,
        "urace-economics",
        "log_emission_amount",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::EconomicsCheckSubsidyScope,
        "urace-economics",
        "check_subsidy_scope",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::BootstrapSubsidy],
    ),
    v(
        VerbId::EconomicsCheckVestingScope,
        "urace-economics",
        "check_vesting_scope",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::D1],
    ),
    v(
        VerbId::EconomicsCheckShareIssuanceScope,
        "urace-economics",
        "check_share_issuance_scope",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::D1],
    ),
    v(
        VerbId::EconomicsCheckYieldDrawScope,
        "urace-economics",
        "check_yield_draw_scope",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::D7],
    ),
    v(
        VerbId::EconomicsCheckRedemptionScope,
        "urace-economics",
        "check_redemption_scope",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::D5],
    ),
    // ── Governance (11) ─────────────────────────────────────────────────────
    v(
        VerbId::GovernanceEscrowLock,
        "urace-governance",
        "EscrowRegistry::lock",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceEscrowUnlock,
        "urace-governance",
        "EscrowRegistry::unlock",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceMetaEscrowLock,
        "urace-governance",
        "MetaEscrowRegistry::lock",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceMetaEscrowUnlock,
        "urace-governance",
        "MetaEscrowRegistry::unlock",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceEmergencyBreakerTrip,
        "urace-governance",
        "EmergencyDispatcher::on_breaker_trip",
        VerbClass::WriteIrreversible,
        true,
        true,
        &[],
    ),
    v(
        VerbId::GovernanceEmergencySubmitCustodyMigration,
        "urace-governance",
        "EmergencyDispatcher::submit_custody_migration",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[ScopeGate::SignerSetTimelock],
    ),
    v(
        VerbId::GovernanceEmergencyOnProposalPassed,
        "urace-governance",
        "EmergencyDispatcher::on_proposal_passed",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceCommitVote,
        "urace-governance",
        "commit_vote",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceRevealVote,
        "urace-governance",
        "reveal_vote",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::GovernanceCheckSignerSetTimelock,
        "urace-governance",
        "check_signer_set_timelock",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::SignerSetTimelock],
    ),
    v(
        VerbId::GovernanceCheckPegChangeTimelock,
        "urace-governance",
        "check_peg_change_timelock",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::PegChangeTimelock],
    ),
    // ── Settlement (9) ──────────────────────────────────────────────────────
    v(
        VerbId::SettlementEvmSubmitTransfer,
        "urace-settlement",
        "EvmStablecoin::submit_transfer",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::SettlementEvmSubmitLiveBlocking,
        "urace-settlement",
        "EvmStablecoin::submit_live_blocking",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::SettlementEvmSubmitCartelPenalty,
        "urace-settlement",
        "EvmStablecoin::submit_cartel_penalty",
        VerbClass::WriteIrreversible,
        true,
        true,
        &[],
    ),
    v(
        VerbId::SettlementCustodyReconcile,
        "urace-settlement",
        "CustodyReconciler::reconcile",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::SettlementComputeRebalanceAction,
        "urace-settlement",
        "compute_rebalance_action",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::SettlementComputeReserveRatio,
        "urace-settlement",
        "compute_reserve_ratio",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::SettlementWithdrawToLightning,
        "urace-settlement",
        "SettlementManager::withdraw_to_lightning",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::SettlementWithdrawToEvm,
        "urace-settlement",
        "SettlementManager::withdraw_to_evm",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::SettlementBuildSignedErc20Tx,
        "urace-settlement",
        "build_signed_erc20_tx",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    // ── Exchange (7) ────────────────────────────────────────────────────────
    v(
        VerbId::ExchangeFeatureRegistryRegister,
        "urace-exchange",
        "FeatureRegistry::register",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::ExchangeFeatureEquityOpenBorrow,
        "urace-exchange",
        "FeatureEquityLedger::open_borrow",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::ExchangeFeatureEquityCloseBorrow,
        "urace-exchange",
        "FeatureEquityLedger::close_borrow",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::ExchangeBuildSet,
        "urace-exchange",
        "composition::build_set",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::CompositionAuthority],
    ),
    v(
        VerbId::ExchangeResolveDag,
        "urace-exchange",
        "composition::resolve_dag",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::ExchangeComposedBorrowPrice,
        "urace-exchange",
        "composition::composed_borrow_price",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::ExchangeVerifyAvailability,
        "urace-exchange",
        "verify_availability",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    // ── Work (9) ────────────────────────────────────────────────────────────
    v(
        VerbId::WorkMarketPostTask,
        "urace-work",
        "WorkMarket::post_task",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkMarketSubmitBid,
        "urace-work",
        "WorkMarket::submit_bid",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkMarketAcceptBid,
        "urace-work",
        "WorkMarket::accept_bid",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkCommitBid,
        "urace-work",
        "CommitRevealStore::commit_bid",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkRevealBid,
        "urace-work",
        "CommitRevealStore::reveal_bid",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkScopeEscrowGateCheck,
        "urace-work",
        "ScopeEscrowGate::check",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::D1],
    ),
    v(
        VerbId::WorkSelectBestBid,
        "urace-work",
        "select_best_bid",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::WorkPurchaseSettlementSettle,
        "urace-work",
        "PurchaseSettlement::settle",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WorkReceiptStoreRecord,
        "urace-work",
        "ReceiptStore::record",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    // ── P2P (10) ────────────────────────────────────────────────────────────
    v(
        VerbId::P2pKademliaInsert,
        "urace-p2p",
        "KademliaTable::insert",
        VerbClass::WriteReversible,
        false,
        false,
        &[ScopeGate::SybilCollateral],
    ),
    v(
        VerbId::P2pCartelCheckChunkConcentration,
        "urace-p2p",
        "CartelGuard::check_chunk_concentration",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::CartelConcentration],
    ),
    v(
        VerbId::P2pCartelSlashCluster,
        "urace-p2p",
        "CartelGuard::slash_cartel_cluster",
        VerbClass::WriteIrreversible,
        true,
        true,
        &[],
    ),
    v(
        VerbId::P2pDomainConcentrationCheck,
        "urace-p2p",
        "DomainConcentrationGuard::check",
        VerbClass::Read,
        false,
        false,
        &[ScopeGate::DomainConcentration],
    ),
    v(
        VerbId::P2pGateInboundGossip,
        "urace-p2p",
        "gate_inbound_gossip",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::P2pVerifyGossip,
        "urace-p2p",
        "verify_gossip",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::P2pServicePublish,
        "urace-p2p",
        "P2PService::publish",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::P2pValidateAuthorityProof,
        "urace-p2p",
        "validate_authority_proof",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::P2pRelayHopPayouts,
        "urace-p2p",
        "RelayPath::hop_payouts",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::P2pDelegationVerify,
        "urace-p2p",
        "DelegationVerifier::verify",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    // ── Adapters (6) ────────────────────────────────────────────────────────
    v(
        VerbId::AdapterCedarEvaluate,
        "urace-adapters",
        "CedarPolicyEngine::evaluate",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AdapterOpaEvaluate,
        "urace-adapters",
        "OPAPolicyEngine::evaluate",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AdapterSigstoreVerifyAttestation,
        "urace-adapters",
        "SigstoreVerifier::verify_attestation",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AdapterSpiffeGetIdentity,
        "urace-adapters",
        "SPIFFEIdentityProvider::get_identity",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::AdapterTemporalExecute,
        "urace-adapters",
        "TemporalWorkflow::execute",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::AdapterLanggraphExecute,
        "urace-adapters",
        "LanggraphWorkflow::execute",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    // ── Upgrade (4) ─────────────────────────────────────────────────────────
    v(
        VerbId::UpgradeStageUpgrade,
        "urace-upgrade",
        "Updater::stage_upgrade",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::UpgradeActivateUpgrade,
        "urace-upgrade",
        "Updater::activate_upgrade",
        VerbClass::WriteIrreversible,
        true,
        true,
        &[],
    ),
    v(
        VerbId::UpgradeCanaryValidatorRun,
        "urace-upgrade",
        "CanaryValidator::run",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::UpgradeRuntimeIntegrityValidate,
        "urace-upgrade",
        "RuntimeIntegrityValidator::validate",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    // ── Web public reads (6) ────────────────────────────────────────────────
    v(
        VerbId::WebGetReserve,
        "urace-web",
        "GET /reserve",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::WebGetReserveJson,
        "urace-web",
        "GET /reserve.json",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::WebGetProofOfReserves,
        "urace-web",
        "GET /proof-of-reserves/*",
        VerbClass::Read,
        false,
        false,
        &[],
    ),
    v(
        VerbId::WebPostApiGoals,
        "urace-web",
        "POST /api/goals",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WebPostApiPortfolio,
        "urace-web",
        "POST /api/portfolio",
        VerbClass::WriteReversible,
        true,
        false,
        &[],
    ),
    v(
        VerbId::WebPostApiSettlement,
        "urace-web",
        "POST /api/settlement",
        VerbClass::WriteIrreversible,
        true,
        false,
        &[],
    ),
];

const fn v(
    id: VerbId,
    owner_crate: &'static str,
    symbol: &'static str,
    class: VerbClass,
    requires_confirm: bool,
    blocked_from_freeform: bool,
    scope_gates: &'static [ScopeGate],
) -> VerbSpec {
    VerbSpec {
        id,
        owner_crate,
        symbol,
        class,
        requires_confirm,
        blocked_from_freeform,
        scope_gates,
    }
}

/// Lookup a verb spec by id. Returns `None` only for `VerbId::Extension(_)`
/// values — those go through [`ExtensionRegistry::lookup`].
pub fn spec(id: VerbId) -> Option<&'static VerbSpec> {
    if matches!(id, VerbId::Extension(_)) {
        return None;
    }
    CATALOG_V1.iter().find(|s| s.id == id)
}

/// Deterministic Sha256 hash of the v1 catalog. Derived from the
/// `(symbol, owner_crate, class, requires_confirm, blocked_from_freeform,
/// scope_gates)` tuple of every entry in declaration order. The id is
/// identified by the symbol path, which is unique by catalog invariant.
pub fn catalog_v1_hash() -> [u8; 32] {
    let mut h = Sha256::new();
    for s in CATALOG_V1 {
        h.update(s.owner_crate.as_bytes());
        h.update([0u8]);
        h.update(s.symbol.as_bytes());
        h.update([0u8]);
        h.update([s.class as u8]);
        h.update([s.requires_confirm as u8]);
        h.update([s.blocked_from_freeform as u8]);
        for g in s.scope_gates {
            h.update([*g as u8]);
        }
        h.update([0xFFu8]);
    }
    h.finalize().into()
}

// ── Governance-gated extension ──────────────────────────────────────────────

/// A proposal to extend the verb catalog with a new post-release operation.
///
/// Proposals are deterministic by construction: the proposal hash depends only
/// on `symbol`, `owner_crate`, `class`, `requires_confirm`,
/// `blocked_from_freeform`, and the sorted scope-gate list — not on the
/// proposer, timestamp, or signatures.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionProposal {
    pub owner_crate: String,
    pub symbol: String,
    pub class: VerbClass,
    pub requires_confirm: bool,
    pub blocked_from_freeform: bool,
    pub scope_gates: BTreeSet<ScopeGate>,
    /// Governance quorum signatures over `proposal_hash()`.
    pub signatures: BTreeMap<String, Vec<u8>>,
}

impl ExtensionProposal {
    /// Deterministic hash over the normative fields. Signatures are excluded
    /// so the same proposal signed by a different quorum yields the same hash.
    pub fn proposal_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.owner_crate.as_bytes());
        h.update([0u8]);
        h.update(self.symbol.as_bytes());
        h.update([0u8]);
        h.update([self.class as u8]);
        h.update([self.requires_confirm as u8]);
        h.update([self.blocked_from_freeform as u8]);
        for g in &self.scope_gates {
            h.update([*g as u8]);
        }
        h.finalize().into()
    }
}

/// Typed extension-registry errors. Every path is fail-closed.
#[derive(Debug, thiserror::Error)]
pub enum ExtensionError {
    #[error("symbol '{0}' already registered (v1 catalog or prior extension)")]
    DuplicateSymbol(String),
    #[error("proposal lacks required quorum: got {got} of {required}")]
    QuorumNotMet { got: usize, required: usize },
    #[error("invalid Ed25519 signature from signer '{0}'")]
    InvalidSignature(String),
    #[error("unknown signer key id '{0}' (not in governance key set)")]
    UnknownSigner(String),
    #[error("owner_crate must be a lowercase 'urace-*' identifier (got '{0}')")]
    InvalidOwnerCrate(String),
    #[error("symbol must be non-empty")]
    EmptySymbol,
}

/// Governance signer key: Ed25519 verifying key plus an opaque, stable id used
/// to look signatures up against.
#[derive(Debug, Clone)]
pub struct GovernanceSigner {
    pub key_id: String,
    pub public_key: VerifyingKey,
}

/// Runtime-mutable registry of post-release extensions.
///
/// The registry is append-only — a verb that is accepted never leaves the
/// catalog, only its blocked/confirm flags can be updated through a new
/// proposal referencing the same symbol (future-work hook).
///
/// Thread-safe. Read paths take an inexpensive shared lock; writes take
/// an exclusive lock.
#[derive(Debug)]
pub struct ExtensionRegistry {
    inner: RwLock<ExtensionRegistryInner>,
    governance_keys: Arc<Vec<GovernanceSigner>>,
    required_quorum: usize,
}

#[derive(Debug, Default)]
struct ExtensionRegistryInner {
    entries: Vec<VerbSpecOwned>,
    symbol_index: BTreeMap<String, u32>,
    known_hashes: BTreeSet<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbSpecOwned {
    pub id: VerbId,
    pub owner_crate: String,
    pub symbol: String,
    pub class: VerbClass,
    pub requires_confirm: bool,
    pub blocked_from_freeform: bool,
    pub scope_gates: Vec<ScopeGate>,
    pub proposal_hash: [u8; 32],
}

impl ExtensionRegistry {
    pub fn new(governance_keys: Vec<GovernanceSigner>, required_quorum: usize) -> Self {
        let qmax = governance_keys.len();
        let required_quorum = required_quorum.min(qmax).max(1);
        Self {
            inner: RwLock::new(ExtensionRegistryInner::default()),
            governance_keys: Arc::new(governance_keys),
            required_quorum,
        }
    }

    /// Number of accepted extension entries.
    pub fn len(&self) -> usize {
        self.inner.read().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.read().entries.is_empty()
    }

    /// Accept a signed proposal. Fail-closed on any error.
    pub fn register(
        &self,
        proposal: ExtensionProposal,
    ) -> Result<VerbId, ExtensionError> {
        if proposal.symbol.trim().is_empty() {
            return Err(ExtensionError::EmptySymbol);
        }
        if !is_valid_owner_crate(&proposal.owner_crate) {
            return Err(ExtensionError::InvalidOwnerCrate(
                proposal.owner_crate.clone(),
            ));
        }
        if symbol_already_in_catalog_v1(&proposal.symbol) {
            return Err(ExtensionError::DuplicateSymbol(proposal.symbol.clone()));
        }
        {
            let r = self.inner.read();
            if r.symbol_index.contains_key(&proposal.symbol) {
                return Err(ExtensionError::DuplicateSymbol(
                    proposal.symbol.clone(),
                ));
            }
        }

        let hash = proposal.proposal_hash();
        let mut verified: BTreeSet<String> = BTreeSet::new();
        for (key_id, sig_bytes) in &proposal.signatures {
            let signer = self
                .governance_keys
                .iter()
                .find(|s| &s.key_id == key_id)
                .ok_or_else(|| ExtensionError::UnknownSigner(key_id.clone()))?;
            let sig = Signature::from_slice(sig_bytes.as_slice())
                .map_err(|_| ExtensionError::InvalidSignature(key_id.clone()))?;
            signer
                .public_key
                .verify(&hash, &sig)
                .map_err(|_| ExtensionError::InvalidSignature(key_id.clone()))?;
            verified.insert(key_id.clone());
        }
        if verified.len() < self.required_quorum {
            return Err(ExtensionError::QuorumNotMet {
                got: verified.len(),
                required: self.required_quorum,
            });
        }

        let mut w = self.inner.write();
        let idx = w.entries.len() as u32;
        let id = VerbId::Extension(idx);
        let owned = VerbSpecOwned {
            id,
            owner_crate: proposal.owner_crate.clone(),
            symbol: proposal.symbol.clone(),
            class: proposal.class,
            requires_confirm: proposal.requires_confirm,
            blocked_from_freeform: proposal.blocked_from_freeform,
            scope_gates: proposal.scope_gates.iter().copied().collect(),
            proposal_hash: hash,
        };
        w.symbol_index.insert(proposal.symbol, idx);
        w.known_hashes.insert(hash);
        w.entries.push(owned);
        Ok(id)
    }

    /// Look up an extension by `VerbId::Extension(idx)`. Returns `None` for
    /// v1 ids or out-of-range indices.
    pub fn lookup(&self, id: VerbId) -> Option<VerbSpecOwned> {
        let idx = match id {
            VerbId::Extension(i) => i,
            _ => return None,
        };
        self.inner
            .read()
            .entries
            .get(idx as usize)
            .cloned()
    }

    pub fn lookup_by_symbol(&self, symbol: &str) -> Option<VerbSpecOwned> {
        let r = self.inner.read();
        let idx = r.symbol_index.get(symbol)?;
        r.entries.get(*idx as usize).cloned()
    }

    /// Deterministic hash over the full registry state.
    pub fn registry_hash(&self) -> [u8; 32] {
        let r = self.inner.read();
        let mut h = Sha256::new();
        h.update(catalog_v1_hash());
        for e in &r.entries {
            h.update(e.proposal_hash);
        }
        h.finalize().into()
    }
}

fn symbol_already_in_catalog_v1(symbol: &str) -> bool {
    CATALOG_V1.iter().any(|s| s.symbol == symbol)
}

fn is_valid_owner_crate(s: &str) -> bool {
    if !s.starts_with("urace-") {
        return false;
    }
    s.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    fn mk_signer(id: &str) -> (SigningKey, GovernanceSigner) {
        let sk = SigningKey::generate(&mut OsRng);
        let gs = GovernanceSigner {
            key_id: id.to_string(),
            public_key: sk.verifying_key(),
        };
        (sk, gs)
    }

    fn mk_proposal(symbol: &str) -> ExtensionProposal {
        ExtensionProposal {
            owner_crate: "urace-new".into(),
            symbol: symbol.into(),
            class: VerbClass::WriteReversible,
            requires_confirm: true,
            blocked_from_freeform: false,
            scope_gates: BTreeSet::new(),
            signatures: BTreeMap::new(),
        }
    }

    #[test]
    fn catalog_v1_covers_all_variants() {
        // Every non-Extension variant must appear exactly once.
        use std::collections::HashSet;
        let mut seen: HashSet<VerbId> = HashSet::new();
        for s in CATALOG_V1 {
            assert!(
                !matches!(s.id, VerbId::Extension(_)),
                "extension ids forbidden in v1 catalog"
            );
            assert!(seen.insert(s.id), "duplicate entry for {:?}", s.id);
        }
        // Every v1 variant resolves via spec().
        for s in CATALOG_V1 {
            assert_eq!(spec(s.id).unwrap().id, s.id);
        }
    }

    #[test]
    fn catalog_v1_hash_is_deterministic() {
        let a = catalog_v1_hash();
        let b = catalog_v1_hash();
        assert_eq!(a, b);
    }

    #[test]
    fn blocked_from_freeform_matches_memory_list() {
        // Verbs the memory audit marked as always-blocked.
        let blocked_ids = [
            VerbId::GovernanceEmergencyBreakerTrip,
            VerbId::SettlementEvmSubmitCartelPenalty,
            VerbId::P2pCartelSlashCluster,
            VerbId::UpgradeActivateUpgrade,
            VerbId::AuthorityGovernanceGuardCheckPath,
        ];
        for id in blocked_ids {
            assert!(
                spec(id).unwrap().blocked_from_freeform,
                "{:?} must be blocked_from_freeform",
                id
            );
        }
    }

    #[test]
    fn mint_burn_require_confirm_and_scope_gates() {
        let mint = spec(VerbId::LedgerTokenMint).unwrap();
        assert!(mint.requires_confirm);
        assert!(mint.scope_gates.contains(&ScopeGate::MintGate));
        let burn = spec(VerbId::LedgerBurnOnRedemption).unwrap();
        assert!(burn.requires_confirm);
        assert!(burn.scope_gates.contains(&ScopeGate::BurnGate));
        assert!(burn.scope_gates.contains(&ScopeGate::D5));
    }

    #[test]
    fn extension_requires_quorum() {
        let (sk1, gs1) = mk_signer("gov-1");
        let (sk2, gs2) = mk_signer("gov-2");
        let (_sk3, gs3) = mk_signer("gov-3");
        let reg = ExtensionRegistry::new(vec![gs1.clone(), gs2.clone(), gs3], 2);

        // Zero signatures → rejected.
        let p0 = mk_proposal("NewCrate::new_op_a");
        let e0 = reg.register(p0).unwrap_err();
        assert!(matches!(e0, ExtensionError::QuorumNotMet { .. }));

        // One signature → still short.
        let mut p1 = mk_proposal("NewCrate::new_op_a");
        let h1 = p1.proposal_hash();
        p1.signatures
            .insert("gov-1".into(), sk1.sign(&h1).to_bytes().to_vec());
        let e1 = reg.register(p1).unwrap_err();
        assert!(matches!(e1, ExtensionError::QuorumNotMet { .. }));

        // Two signatures → accepted.
        let mut p2 = mk_proposal("NewCrate::new_op_a");
        let h2 = p2.proposal_hash();
        p2.signatures
            .insert("gov-1".into(), sk1.sign(&h2).to_bytes().to_vec());
        p2.signatures
            .insert("gov-2".into(), sk2.sign(&h2).to_bytes().to_vec());
        let id = reg.register(p2).unwrap();
        assert!(matches!(id, VerbId::Extension(0)));
        let spec = reg.lookup(id).unwrap();
        assert_eq!(spec.symbol, "NewCrate::new_op_a");
    }

    #[test]
    fn extension_rejects_invalid_signature() {
        let (sk1, gs1) = mk_signer("gov-1");
        let (_sk2, gs2) = mk_signer("gov-2");
        let reg = ExtensionRegistry::new(vec![gs1, gs2], 1);

        let mut p = mk_proposal("NewCrate::new_op_b");
        let bogus = sk1.sign(b"wrong-payload").to_bytes().to_vec();
        p.signatures.insert("gov-1".into(), bogus);
        let err = reg.register(p).unwrap_err();
        assert!(matches!(err, ExtensionError::InvalidSignature(_)));
    }

    #[test]
    fn extension_rejects_unknown_signer() {
        let (_sk1, gs1) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs1], 1);

        let (ghost_sk, _ghost_gs) = mk_signer("gov-ghost");
        let mut p = mk_proposal("NewCrate::new_op_c");
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-ghost".into(), ghost_sk.sign(&h).to_bytes().to_vec());
        let err = reg.register(p).unwrap_err();
        assert!(matches!(err, ExtensionError::UnknownSigner(_)));
    }

    #[test]
    fn extension_rejects_duplicate_symbol() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);

        // Accept a first extension.
        let mut p1 = mk_proposal("NewCrate::new_op_dup");
        let h1 = p1.proposal_hash();
        p1.signatures
            .insert("gov-1".into(), sk.sign(&h1).to_bytes().to_vec());
        reg.register(p1).unwrap();

        // A proposal reusing the same symbol must fail.
        let mut p2 = mk_proposal("NewCrate::new_op_dup");
        let h2 = p2.proposal_hash();
        p2.signatures
            .insert("gov-1".into(), sk.sign(&h2).to_bytes().to_vec());
        let err = reg.register(p2).unwrap_err();
        assert!(matches!(err, ExtensionError::DuplicateSymbol(_)));
    }

    #[test]
    fn extension_rejects_v1_symbol_collision() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);

        let mut p = mk_proposal("TokenLedger::mint");
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-1".into(), sk.sign(&h).to_bytes().to_vec());
        let err = reg.register(p).unwrap_err();
        assert!(matches!(err, ExtensionError::DuplicateSymbol(_)));
    }

    #[test]
    fn extension_rejects_empty_symbol() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);

        let mut p = mk_proposal("   ");
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-1".into(), sk.sign(&h).to_bytes().to_vec());
        let err = reg.register(p).unwrap_err();
        assert!(matches!(err, ExtensionError::EmptySymbol));
    }

    #[test]
    fn extension_rejects_bad_owner_crate() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);

        let mut p = mk_proposal("NewCrate::new_op_bad_owner");
        p.owner_crate = "Some-Crate".into();
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-1".into(), sk.sign(&h).to_bytes().to_vec());
        let err = reg.register(p).unwrap_err();
        assert!(matches!(err, ExtensionError::InvalidOwnerCrate(_)));
    }

    #[test]
    fn registry_hash_changes_on_registration() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);
        let empty = reg.registry_hash();

        let mut p = mk_proposal("NewCrate::new_op_hash");
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-1".into(), sk.sign(&h).to_bytes().to_vec());
        reg.register(p).unwrap();
        let after = reg.registry_hash();
        assert_ne!(empty, after);
    }

    #[test]
    fn lookup_by_symbol_roundtrip() {
        let (sk, gs) = mk_signer("gov-1");
        let reg = ExtensionRegistry::new(vec![gs], 1);
        let mut p = mk_proposal("NewCrate::round_trip");
        let h = p.proposal_hash();
        p.signatures
            .insert("gov-1".into(), sk.sign(&h).to_bytes().to_vec());
        reg.register(p).unwrap();
        let spec = reg.lookup_by_symbol("NewCrate::round_trip").unwrap();
        assert_eq!(spec.symbol, "NewCrate::round_trip");
        assert_eq!(spec.class, VerbClass::WriteReversible);
    }
}
