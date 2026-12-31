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

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    NonceTooLow {
        address: String,
        submitted: u64,
        on_chain: u64,
    },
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
    /// Settlement would drain the pool below what is needed to back outstanding UCR.
    #[error("pool underfunded: pool_balance {pool_balance} × peg_rate {peg_rate} < outstanding {outstanding}")]
    PoolUnderfunded {
        pool_balance: u64,
        outstanding: u64,
        peg_rate: u64,
    },
    /// Payment proof failed verification — borrow rejected.
    #[error("payment proof invalid: {reason}")]
    PaymentProofInvalid { reason: String },
    /// Settlement rail is not compiled in this build (feature-gated off).
    /// Rebuild with `--features lightning` to re-enable.
    #[error("settlement rail not enabled: {rail} — rebuild with --features lightning")]
    RailNotEnabled { rail: String },
}

impl SettlementError {
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            SettlementError::Transient(_)
                | SettlementError::NetworkError(_)
                | SettlementError::RpcUnavailable(_)
                | SettlementError::NonceTooLow { .. }
        )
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

/// ArchitectureCertificate — Ed25519-signed proof that a topology was certified by a known key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchitectureCertificate {
    pub topology_version: u64,
    pub certified_at: String,
    /// Hex-encoded 32-byte Ed25519 public key of the certifier.
    pub certifier_id: String,
    /// Hex-encoded 64-byte Ed25519 signature over `sha256(topology_version_be || manifest_sha256_bytes || certified_at_bytes)`.
    pub signature_hex: String,
}

impl TopologyLock {
    /// Create a new topology lock, validating stages and computing the manifest SHA-256.
    pub fn new(model_ref: String, stages: Vec<TopologyStage>) -> Result<Self, String> {
        let manifest_sha256 = Self::compute_manifest_hash(&stages)?;
        let lock = TopologyLock {
            version: 1,
            model_ref,
            manifest_sha256,
            stages,
        };
        lock.validate()?;
        Ok(lock)
    }

    /// Produce an updated topology with monotonically incremented version.
    pub fn update(&self, new_stages: Vec<TopologyStage>) -> Result<Self, String> {
        let manifest_sha256 = Self::compute_manifest_hash(&new_stages)?;
        let lock = TopologyLock {
            version: self.version + 1,
            model_ref: self.model_ref.clone(),
            manifest_sha256,
            stages: new_stages,
        };
        lock.validate()?;
        Ok(lock)
    }

    /// Return the manifest hash for this topology.
    pub fn manifest_hash(&self) -> &str {
        &self.manifest_sha256
    }

    /// Full validation: non-empty, no overlaps, no gaps, full coverage from 0, no empty nodes,
    /// and manifest hash matches computed value.
    pub fn validate(&self) -> Result<(), String> {
        if self.stages.is_empty() {
            return Err("topology has no stages".into());
        }
        for s in &self.stages {
            if s.node.is_empty() {
                return Err("topology stage has empty node identifier".into());
            }
        }
        let mut sorted = self.stages.clone();
        sorted.sort_by_key(|s| s.layer_start);
        // Must start at layer 0.
        if sorted[0].layer_start != 0 {
            return Err(format!(
                "topology does not start at layer 0 (first stage starts at {})",
                sorted[0].layer_start
            ));
        }
        for w in sorted.windows(2) {
            // Overlap: current end >= next start.
            if w[0].layer_end >= w[1].layer_start {
                return Err(format!(
                    "stage overlap: {}-{} overlaps {}-{}",
                    w[0].layer_start, w[0].layer_end, w[1].layer_start, w[1].layer_end
                ));
            }
            // Gap: current end + 1 must equal next start.
            if w[0].layer_end + 1 != w[1].layer_start {
                return Err(format!(
                    "stage gap between {}-{} and {}-{}",
                    w[0].layer_start, w[0].layer_end, w[1].layer_start, w[1].layer_end
                ));
            }
        }
        // Verify manifest hash matches stored value.
        let computed = Self::compute_manifest_hash(&self.stages)
            .map_err(|e| format!("manifest hash computation failed: {e}"))?;
        if computed != self.manifest_sha256 {
            return Err("manifest_sha256 does not match computed hash of stages".into());
        }
        Ok(())
    }

    fn compute_manifest_hash(stages: &[TopologyStage]) -> Result<String, String> {
        let canonical = serde_json::to_string(stages)
            .map_err(|e| format!("failed to serialize stages: {e}"))?;
        let hash = Sha256::digest(canonical.as_bytes());
        Ok(hex::encode(hash))
    }
}

impl ArchitectureCertificate {
    /// Sign a topology and produce a certificate.
    ///
    /// `signing_key` is an Ed25519 `SigningKey`; the verifying key (public key) is stored
    /// hex-encoded in `certifier_id`.
    pub fn new(topology_version: u64, signing_key: &SigningKey, manifest_sha256: &str) -> Self {
        let certified_at = {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_else(|_| "0".into())
        };
        let msg = Self::build_message(topology_version, manifest_sha256, &certified_at);
        let sig: ed25519_dalek::Signature = signing_key.sign(&msg);
        let certifier_id = hex::encode(signing_key.verifying_key().to_bytes());
        ArchitectureCertificate {
            topology_version,
            certified_at,
            certifier_id,
            signature_hex: hex::encode(sig.to_bytes()),
        }
    }

    /// Verify that this certificate corresponds to the given topology lock.
    ///
    /// Returns `true` only when the Ed25519 signature is valid, the topology_version matches,
    /// the certifier_id decodes as a valid 32-byte public key, and the signature_hex decodes
    /// as a valid 64-byte signature. Never panics.
    pub fn verify_topology(&self, lock: &TopologyLock) -> bool {
        if self.topology_version != lock.version {
            return false;
        }
        // Decode public key from certifier_id (hex-encoded 32 bytes).
        let pk_bytes = match hex::decode(&self.certifier_id) {
            Ok(b) if b.len() == 32 => {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&b);
                arr
            }
            _ => return false,
        };
        let vk = match VerifyingKey::from_bytes(&pk_bytes) {
            Ok(k) => k,
            Err(_) => return false,
        };
        // Decode signature (hex-encoded 64 bytes).
        let sig_bytes = match hex::decode(&self.signature_hex) {
            Ok(b) if b.len() == 64 => {
                let mut arr = [0u8; 64];
                arr.copy_from_slice(&b);
                arr
            }
            _ => return false,
        };
        let sig = Signature::from_bytes(&sig_bytes);
        let msg = Self::build_message(
            self.topology_version,
            &lock.manifest_sha256,
            &self.certified_at,
        );
        vk.verify(&msg, &sig).is_ok()
    }

    /// Build the message that is signed: sha256(topology_version_be || manifest_sha256_bytes || certified_at_bytes).
    fn build_message(topology_version: u64, manifest_sha256: &str, certified_at: &str) -> Vec<u8> {
        let mut h = Sha256::new();
        h.update(topology_version.to_be_bytes());
        h.update(manifest_sha256.as_bytes());
        h.update(certified_at.as_bytes());
        h.finalize().to_vec()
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

pub mod bulk_router;
pub mod chain_anchor;
pub mod config_guard;
pub mod custody_reconciliation;
pub use bulk_router::{BulkSettlementRouter, DEFAULT_BULK_THRESHOLD_UNITS};
pub use custody_reconciliation::{
    compute_rebalance_action, compute_reserve_ratio, CustodyReconciler, HotMultisigClient,
    RebalanceAction, ReconError, ReconciliationReport,
};
pub mod evm;
pub mod evm_alloy;
#[cfg(feature = "evm-alloy")]
pub mod hot_multisig_adapter;
pub mod shamir_custody;
pub use shamir_custody::{
    AuditEntry as ShamirCustodyAuditEntry, AuditJournal as ShamirCustodyAuditJournal,
    AuditOp as ShamirCustodyAuditOp, CustodyError as ShamirCustodyError, HeldShare, ShamirCustody,
    CUSTODY_SCHEMA,
};
pub mod instruction;
pub mod journal_reader;
pub mod lightning;
#[cfg(feature = "lightning")]
pub mod managed_lightning;
pub mod mesh_llm_passthrough;
pub mod payment_proof;
pub mod rail_adapters;
pub mod scope_gate;
pub mod settlement_manager;

pub use chain_anchor::{
    AnchorReceipt, AnchorStatus, AssetEarning, AssetTransfer, ChainAnchorAdapter,
    ChainAnchorConfig, ChainAnchorError, SealRow, StakeEvent, StakeKind,
};
pub use config_guard::{ConfigChanged, SettlementConfigGuard};
pub use evm::{
    build_signed_erc20_tx, build_signed_erc20_tx_raw, ContractEntry, ContractRegistry, EvmConfig,
    EvmSettlementAdapter, POLYGON_CHAIN_ID, POLYGON_ERC20_GAS_LIMIT, POLYGON_GAS_PRICE_GWEI,
    POLYGON_MAINNET_RPC, POLYGON_USDC_ADDRESS,
};
pub use instruction::{
    InstructionStatus, SettlementInstruction as EcoSettlementInstruction,
    SettlementInstructionBuilder, SettlementRail as EcoSettlementRail,
};
pub use journal_reader::SettlementJournalReader;
pub use lightning::LightningRail;
#[cfg(feature = "lightning")]
pub use managed_lightning::{
    LightningProvider, ManagedLightningClient, ManagedLightningReceipt, MANAGED_LIGHTNING_RAIL,
};
pub use payment_proof::PaymentProof;
#[cfg(feature = "lightning")]
pub use rail_adapters::LightningSettlementAdapter as LightningRailAdapter;
pub use rail_adapters::{
    BankSettlementAdapter as BankRailAdapter, EvmSettlementAdapter as EvmRailAdapter, RailAdapter,
    RailError, SubmitReceipt,
};
pub use settlement_manager::{
    PaymentSettler, SettlementConfig, SettlementConfigError, SettlementManager, SettlementReceipt,
    SettlementRecord, SimulateSettleResult,
};

#[cfg(feature = "lightning")]
pub use lightning::LightningSettlementAdapter;

#[cfg(feature = "evm-alloy")]
pub use evm_alloy::{AlloyEvmAdapter, TxHash as AlloyTxHash};

#[cfg(feature = "evm-alloy")]
pub use hot_multisig_adapter::{HotColdReserveOracle, HotMultisigError, SafeHotMultisigAdapter};

#[cfg(test)]
mod integration_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn make_stage(node: &str, start: u32, end: u32) -> TopologyStage {
        TopologyStage {
            node: node.into(),
            layer_start: start,
            layer_end: end,
        }
    }

    // ── TopologyLock (20-A) ───────────────────────────────────────────────────

    #[test]
    fn topology_lock_valid_single_stage() {
        let lock = TopologyLock::new("model-a".into(), vec![make_stage("node1", 0, 11)]).unwrap();
        assert_eq!(lock.version, 1);
        assert!(!lock.manifest_sha256.is_empty());
        assert!(lock.validate().is_ok());
    }

    #[test]
    fn topology_lock_valid_multi_stage() {
        let stages = vec![make_stage("node1", 0, 5), make_stage("node2", 6, 11)];
        let lock = TopologyLock::new("model-b".into(), stages).unwrap();
        assert!(lock.validate().is_ok());
    }

    #[test]
    fn topology_lock_empty_stages_fails() {
        let err = TopologyLock::new("model-c".into(), vec![]).unwrap_err();
        assert!(err.contains("no stages"), "got: {err}");
    }

    #[test]
    fn topology_lock_overlap_fails() {
        // stages [0,5] and [4,10] overlap because 5 >= 4.
        let stages = vec![make_stage("node1", 0, 5), make_stage("node2", 4, 10)];
        let err = TopologyLock::new("model-d".into(), stages).unwrap_err();
        assert!(err.contains("overlap"), "got: {err}");
    }

    #[test]
    fn topology_lock_gap_fails() {
        // stages [0,4] and [6,10] have a gap at layer 5.
        let stages = vec![make_stage("node1", 0, 4), make_stage("node2", 6, 10)];
        let err = TopologyLock::new("model-e".into(), stages).unwrap_err();
        assert!(err.contains("gap"), "got: {err}");
    }

    #[test]
    fn topology_lock_does_not_start_at_zero_fails() {
        let stages = vec![make_stage("node1", 1, 10)];
        let err = TopologyLock::new("model-f".into(), stages).unwrap_err();
        assert!(err.contains("layer 0"), "got: {err}");
    }

    #[test]
    fn topology_lock_empty_node_fails() {
        let stages = vec![make_stage("", 0, 10)];
        let err = TopologyLock::new("model-g".into(), stages).unwrap_err();
        assert!(err.contains("empty node"), "got: {err}");
    }

    #[test]
    fn topology_lock_version_monotonicity() {
        let lock = TopologyLock::new("model-h".into(), vec![make_stage("n", 0, 5)]).unwrap();
        assert_eq!(lock.version, 1);
        let lock2 = lock.update(vec![make_stage("n", 0, 7)]).unwrap();
        assert_eq!(lock2.version, 2);
        let lock3 = lock2.update(vec![make_stage("n", 0, 9)]).unwrap();
        assert_eq!(lock3.version, 3);
    }

    #[test]
    fn topology_lock_manifest_hash_deterministic() {
        let stages = vec![make_stage("node1", 0, 11)];
        let lock1 = TopologyLock::new("model-i".into(), stages.clone()).unwrap();
        let lock2 = TopologyLock::new("model-i".into(), stages).unwrap();
        assert_eq!(lock1.manifest_sha256, lock2.manifest_sha256);
    }

    // ── ArchitectureCertificate (20-B) ────────────────────────────────────────

    fn make_key() -> SigningKey {
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        SigningKey::generate(&mut rng)
    }

    #[test]
    fn architecture_certificate_valid_cert_verifies() {
        let lock = TopologyLock::new("model-j".into(), vec![make_stage("n", 0, 5)]).unwrap();
        let key = make_key();
        let cert = ArchitectureCertificate::new(lock.version, &key, &lock.manifest_sha256);
        assert!(cert.verify_topology(&lock));
    }

    #[test]
    fn architecture_certificate_tampered_topology_version_fails() {
        let lock = TopologyLock::new("model-k".into(), vec![make_stage("n", 0, 5)]).unwrap();
        let key = make_key();
        let cert = ArchitectureCertificate::new(lock.version, &key, &lock.manifest_sha256);
        // Create a lock with a different version.
        let mut tampered_lock = lock.clone();
        tampered_lock.version = 99;
        assert!(!cert.verify_topology(&tampered_lock));
    }

    #[test]
    fn architecture_certificate_wrong_key_fails() {
        let lock = TopologyLock::new("model-l".into(), vec![make_stage("n", 0, 5)]).unwrap();
        let key1 = make_key();
        let cert = ArchitectureCertificate::new(lock.version, &key1, &lock.manifest_sha256);
        // Tamper certifier_id to use a different key's public key.
        use rand::SeedableRng;
        let mut rng2 = rand::rngs::StdRng::seed_from_u64(99);
        let key2 = SigningKey::generate(&mut rng2);
        let tampered = ArchitectureCertificate {
            certifier_id: hex::encode(key2.verifying_key().to_bytes()),
            ..cert.clone()
        };
        assert!(!tampered.verify_topology(&lock));
    }

    #[test]
    fn architecture_certificate_malformed_hex_returns_false() {
        let lock = TopologyLock::new("model-m".into(), vec![make_stage("n", 0, 5)]).unwrap();
        let key = make_key();
        let cert = ArchitectureCertificate::new(lock.version, &key, &lock.manifest_sha256);
        let bad_sig = ArchitectureCertificate {
            signature_hex: "not_hex!!".into(),
            ..cert.clone()
        };
        assert!(!bad_sig.verify_topology(&lock));
        let bad_pk = ArchitectureCertificate {
            certifier_id: "zzzz".into(),
            ..cert
        };
        assert!(!bad_pk.verify_topology(&lock));
    }
}
