pub mod double_entry;
pub use double_entry::{DoubleEntryLedger, EconomicEvent, LedgerError};

pub mod economic_ledger;
pub use economic_ledger::{
    AccountType as EconomicAccountType, DoubleEntryLedger as EconomicDoubleEntryLedger,
    EconomicAccount, EconomicEvent as EconomicLedgerEvent, LedgerError as EconomicLedgerError,
};

pub mod ledger_signatures;
pub use ledger_signatures::{
    detect_scheme, sign_entry, sign_entry_hmac, verify_chain, verify_chain_entries, ChainError,
    LedgerSigError, LedgerVerifier, SignatureError, SignatureScheme, SignedLedgerEntry,
};

pub mod merkle_audit;
pub use merkle_audit::{
    compute_merkle_root, verify_inclusion, verify_proof, MerkleAuditTree, MerkleProof, MerkleRoot,
};

pub mod federation;
pub use federation::{
    CrossFederationGrant, FederationError, FederationIdentity, FederationTrustRegistry,
};

pub mod reconciliation;
pub use reconciliation::{
    find_divergence, ReconcileError, ReconciliationCoordinator, ReconciliationRecord,
    ReconciliationSession, ReconciliationSessionStatus, ReconciliationStatus,
};

pub mod artifact_dedup;
pub use artifact_dedup::{ArtifactAttributionTracker, DuplicateArtifactError};
pub mod artifact_attribution;
pub use artifact_attribution::{
    ArtifactAttributionLedger, ArtifactAttributionRecord, AttributionError,
};
pub mod acceptance_reward;
pub mod atomic_write;
pub mod borrow_epoch;
pub mod burn_on_redemption;
pub mod dag_reputation;
pub mod drift_outcome_journal;
pub use drift_outcome_journal::{
    DriftOutcomeEntry, DriftOutcomeJournal, DriftOutcomeJournalError,
};
#[cfg(test)]
mod pipeline_tests;
pub use burn_on_redemption::{BurnEntry, BurnError, BurnOnRedemptionLedger};
pub mod audit_exporter;
pub mod burn_schedule;
pub mod compaction;
pub mod credit_ledger;
pub mod escrow;
pub mod genesis_anchor;
pub mod journal;
pub mod ledger_compaction;
pub mod ledger_economics;
pub mod ledger_reputation;
pub mod ledger_sync;
pub mod mint_rate;
pub mod persistent_ledger;
pub mod purchase_record;
pub use purchase_record::{PurchaseError, PurchaseId, PurchaseRecord};
pub mod replay;
pub mod roi_ledger;
pub mod schema_version;
pub mod signed_ledger;
pub mod stake_slash;
pub mod subset_grant;
pub mod token_ledger;
pub mod tokenomics;
pub mod units;
pub mod wash_trade;
pub use persistent_ledger::{PersistenceError, PersistentLedger};
pub mod shared_persistence;
pub use shared_persistence::SharedPersistence;

pub use acceptance_reward::{AcceptanceRewardEngine, RewardError};
pub use atomic_write::{atomic_append_jsonl, atomic_write};
pub use borrow_epoch::{
    BorrowEntry, BorrowEpochLedger, EpochError, EpochSettlement, EpochState, EPOCH_DURATION_SECS,
    PRICE_DISCOVERY_BORROWS,
};
pub use burn_schedule::{apply_burn, burn_amount, burn_tiers, BurnTier};
pub use compaction::{
    check_retention_violations, get_compaction_status, load_amendments, load_index, load_manifest,
    verify_manifest_on_startup, ArchiveAmendment, CompactionEngine, CompactionEvent,
    CompactionFieldError, CompactionIndex, CompactionManifest, CompactionMode, CompactionSummary,
    RetentionGap, RetentionPolicy,
};
pub use credit_ledger::{BatchCreditItem, CreditError, CreditLedger, UNIT};
pub use escrow::{EscrowEntry, EscrowError, EscrowStore};
pub use genesis_anchor::{GenesisAnchorGuard, GenesisChanged};
pub use journal::{Journal, JournalError, JournalEventKind};
pub use ledger_compaction::{compact, CompactionError, CompactionResult};
pub use ledger_economics::{
    auditor_reward, check_circuit_breakers, combined_rep_score, dag_fee_split,
    distribution_fee_units, epoch_decay_amount, feature_borrow_cost_units,
    feature_borrow_cost_with_rep, feature_complexity_score, feature_earn_cap_units,
    supply_pressure_multiplier, wilson_lower, CircuitBreakerState, CircuitBreakerTrip,
    LedgerEconomics, DAG_DEP_WEIGHT, DAG_DIRECT_WEIGHT, MINT_VOLUME_CAP_24H, PEER_EXODUS_THRESHOLD,
    PRICE_SPIKE_THRESHOLD,
};
pub use ledger_reputation::{
    bootstrap_reputation, detect_reputation_laundering, discount, usage_reputation_delta,
    KarmaLedger, KarmaState, LaunderingReport, PeerGenesisRecord, ReputationEntry, ReputationError,
    ReputationStore, ReputationTransfer, DEFAULT_DECAY_RATE, GENESIS_REPUTATION_SCORE,
    KARMA_EJECTION_THRESHOLD, KARMA_HALF_LIFE_EPOCHS, KARMA_MIN_FOR_ACTIVE,
    LAUNDERING_CYCLE_WINDOW_SECS, LAUNDERING_DUST_FLOOR,
};
pub use ledger_sync::{
    apply_tail_payload, balance_from_seal, build_sync_attestation, build_sync_payload,
    exchange_checkpoint, fork_resolution_policy, latest_seal, prune_to_window, row_sha256,
    sync_summary, tail_since_seal, verify_tail, CheckpointRecord, ForkAction, ForkResolution,
    MergeResult, SyncAttestation, SyncPayload, SyncSummary, DEFAULT_TAIL_ROWS,
    SCHEMA as LEDGER_SYNC_SCHEMA,
};
pub use mint_rate::{MintRateWindow, HONEST_PEER_FRACTION, RATE_MULTIPLIER, WINDOW_SECS};
pub use roi_ledger::{RoiEntry, RoiLedger};
pub use schema_version::{
    can_read_schema, validate_row_schema, SchemaVersionError, CURRENT_SCHEMA_VERSION,
};
pub use signed_ledger::{
    pack, unpack, AppendResult, BlockPayload, HeadRecord, Ledger, LedgerIdentity, SignedBlock,
    SignedLedgerError, VerifyReport, LEDGER_SCHEMA_VERSION,
};
pub use stake_slash::{
    apply_slash, compute_slash, SlashReason, SlashRecord, SLASH_RATE_FRAUD,
    SLASH_RATE_INVALID_WORK, SLASH_RATE_PROTOCOL_VIOLATION,
};
pub use subset_grant::{GrantDhtBackend, SubsetGrant, SubsetGrantError, SubsetGrantLedger};
pub use token_ledger::PEER_CAP;
pub use token_ledger::{TokenLedger, TokenLedgerError, DEFAULT_BASELINE_GRANT};
pub use tokenomics::{
    mint_amount, mint_amount_with_attestation, mint_amount_with_quality,
    mint_on_qualified_acceptance, within_epoch_supply_cap, AttestationSet,
    DEFAULT_EPOCH_SUPPLY_CAP, UCR_TO_SAT,
};
pub use units::{
    earn_units as units_earn, from_chain_units, from_display, spend_units as units_spend,
    to_chain_units, to_display, UnitsError,
};
pub use wash_trade::{
    canonicalise_ring, detect_collusion_rings, detect_wash_trades, CollusionRing, TransferRecord,
    WashTradePair, MAX_RING_DEPTH, WASH_TRADE_WINDOW_SECS,
};

pub mod rag_index;
pub use rag_index::{ClaimId, Embedder, HashEmbedder, RagEntry, RagIndex, RegressionSuite};
pub use rag_index::{FastEmbedder, PersistentRagIndex, WalWriter};

pub mod dry_run;
pub use dry_run::{DryRunLedger, DryRunWrite};

pub mod provenance;
pub use provenance::{ClaimProvenance, Material, Product, ProvenanceSigner, SignedProvenance};

// O2: HMAC audit chain already complete per existing implementation.
// ledger_signatures, signed_ledger, and merkle_audit provide the full HMAC-chained
// audit log for all state mutations. See verify_chain / verify_chain_entries in
// ledger_signatures.rs and SignedBlock in signed_ledger.rs.

/// Provenance tag for a credit ledger entry — identifies which settlement rail
/// produced the credit so journal auditors can correlate entries with rail logs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettlementSource {
    Lightning,
    Evm,
    ManagedLightning,
    Internal,
}

impl SettlementSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Lightning => "lightning",
            Self::Evm => "evm",
            Self::ManagedLightning => "managed_lightning",
            Self::Internal => "internal",
        }
    }
}
