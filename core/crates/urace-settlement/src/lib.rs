//! R-11: Economic settlement — EVM stub + Lightning Network rail.
//!
//! Settlement rails:
//! - `evm`       — EVM JSON-RPC stub (ported from `eth_settlement_adapter.py`)
//! - `lightning` — Lightning Network via ldk-node (feature-gated, MIT)
//! - `none`      — internal UCR accounting only
//!
//! UCR stays as internal accounting unit.
//! Settlement rails are external only — activated by operator config.
//!
//! TopologyLock and ArchitectureCertificate stubs are intentionally preserved
//! (see `eth_settlement_adapter.py` invariant).

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SettlementError {
    #[error("RPC error: {0}")]
    Rpc(String),
    #[error("RPC call failed: {0}")]
    RpcError(String),
    #[error("network error: {0}")]
    NetworkError(String),
    #[error("settlement rail not configured: {0}")]
    NotConfigured(String),
    #[error("transaction simulation failed: {0}")]
    SimulationFailed(String),
    /// Nonce is lower than the on-chain nonce — tx would be rejected.
    #[error("nonce too low for address {address}: submitted {submitted}, on-chain {on_chain}")]
    NonceTooLow { address: String, submitted: u64, on_chain: u64 },
    /// Gas price is too low to be included by miners.
    #[error("gas price too low: {price_gwei} gwei")]
    GasTooLow { price_gwei: u64 },
    /// RPC endpoint is unreachable or returned an unexpected error.
    #[error("RPC unavailable: {0}")]
    RpcUnavailable(String),
    /// On-chain contract call failed (reverted or errored).
    #[error("contract error: {0}")]
    ContractError(String),
    /// Payment confirmation polling timed out.
    #[error("payment confirmation timed out after {secs}s")]
    Timeout { secs: u64 },
    /// Transient failure — safe to retry (network hiccup, nonce conflict, rate limit).
    #[error("transient settlement error: {0}")]
    Transient(String),
    /// API key was rejected by the upstream service (401 / 403).
    #[error("authentication failed: {0}")]
    AuthFailed(String),
    /// Receipt polling exhausted all retry attempts without a confirmed receipt.
    #[error("receipt timeout for tx {tx_hash} after {attempts} attempts")]
    ReceiptTimeout { tx_hash: String, attempts: u32 },
    /// Wallet balance is below the estimated gas cost for the transaction.
    #[error("insufficient funds: balance {balance_wei} wei < required {required_wei} wei")]
    InsufficientFunds { balance_wei: u64, required_wei: u64 },
    /// A settlement is already in-flight; concurrent call rejected to prevent double-spend.
    #[error("settlement already in progress — wait for the current cycle to complete")]
    AlreadySettling,
}

impl SettlementError {
    pub fn is_transient(&self) -> bool {
        matches!(self, SettlementError::Transient(_)
            | SettlementError::NetworkError(_)
            | SettlementError::RpcUnavailable(_)
            | SettlementError::NonceTooLow { .. })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SettlementRail {
    Evm,
    Lightning,
    None,
    /// Explicit no-op rail: operator acknowledged that no settlement rail is configured.
    /// Distinct from `None` — logged at `info!` so operators see UCR accumulation clearly.
    #[serde(rename = "none-confirmed")]
    NoneConfirmed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementResult {
    pub status: String,
    pub tx_hash: Option<String>,
    pub error: Option<String>,
    pub rail: SettlementRail,
}

/// TopologyLock — immutable record of a committed model-split topology.
/// Intentionally a stub; full implementation deferred to Phase X3.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyLock {
    pub version: u64,
    pub model_ref: String,
    pub manifest_sha256: String,
    pub stages: Vec<TopologyStage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyStage {
    pub node: String,
    pub layer_start: u32,
    pub layer_end: u32,
}

/// ArchitectureCertificate — stub, intentionally preserved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchitectureCertificate {
    pub topology_version: u64,
    pub certified_at: String,
    pub certifier_id: String,
    pub signature_hex: String,
}

impl TopologyLock {
    /// Return the manifest hash for this topology.
    pub fn manifest_hash(&self) -> &str {
        &self.manifest_sha256
    }

    /// Validate that all stage layer ranges are non-overlapping.
    ///
    /// Stages are sorted by `layer_start` before checking for overlaps.
    /// An empty stage list is rejected (a topology must have at least one stage).
    pub fn validate(&self) -> Result<(), String> {
        if self.stages.is_empty() {
            return Err("topology has no stages".into());
        }
        let mut sorted = self.stages.clone();
        sorted.sort_by_key(|s| s.layer_start);
        for w in sorted.windows(2) {
            if w[0].layer_end > w[1].layer_start {
                return Err(format!(
                    "stage overlap: {}-{} overlaps {}-{}",
                    w[0].layer_start, w[0].layer_end, w[1].layer_start, w[1].layer_end
                ));
            }
        }
        Ok(())
    }
}

impl ArchitectureCertificate {
    /// Verify that this certificate corresponds to the given topology.
    ///
    /// Checks:
    /// - `topology_version` matches `lock.version`.
    /// - `certifier_id` is non-empty.
    /// - `signature_hex` is exactly 64 hex chars (32-byte signature).
    pub fn verify_topology(&self, lock: &TopologyLock) -> bool {
        self.topology_version == lock.version
            && !self.certifier_id.is_empty()
            && self.signature_hex.len() == 64
    }
}

/// Uniform interface for a single settlement rail.
///
/// Each rail implementation (EVM, managed Lightning, mesh passthrough) implements
/// this trait so `SettlementManager` can dispatch via a consistent API rather than
/// holding separate optional fields with repeated match arms.
pub trait RailHandler: Send + Sync {
    /// Settle `amount_ucr` to `recipient` for `work_ref`.
    fn settle_amount(&self, amount_ucr: i64, recipient: &str, work_ref: &str) -> SettlementResult;
    /// Stable identifier for this rail (e.g. `"evm"`, `"managed_lightning"`).
    fn rail_name(&self) -> &'static str;
}

pub mod chain_anchor;
pub mod config_guard;
pub mod evm;
pub mod journal_reader;
pub mod lightning;
pub mod managed_lightning;
pub mod mesh_llm_passthrough;
pub mod settlement_manager;

pub use chain_anchor::{
    AnchorReceipt, AnchorStatus, AssetEarning, AssetTransfer, ChainAnchorAdapter,
    ChainAnchorConfig, ChainAnchorError, SealRow, StakeEvent, StakeKind,
};
pub use evm::{
    build_signed_erc20_tx, build_signed_erc20_tx_raw, ContractEntry, ContractRegistry, EvmConfig,
    EvmSettlementAdapter, POLYGON_CHAIN_ID, POLYGON_ERC20_GAS_LIMIT, POLYGON_GAS_PRICE_GWEI,
    POLYGON_MAINNET_RPC, POLYGON_USDC_ADDRESS,
};
pub use lightning::LightningRail;
pub use managed_lightning::{
    LightningProvider, ManagedLightningClient, ManagedLightningReceipt, MANAGED_LIGHTNING_RAIL,
};
pub use config_guard::{ConfigChanged, SettlementConfigGuard};
pub use journal_reader::SettlementJournalReader;
pub use settlement_manager::{
    PaymentSettler, SettlementConfig, SettlementConfigError, SettlementManager, SettlementReceipt,
    SettlementRecord, SimulateSettleResult,
};

#[cfg(feature = "lightning")]
pub use lightning::LightningSettlementAdapter;
