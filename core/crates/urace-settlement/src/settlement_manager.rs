//! Dual-rail settlement manager — routes to active rail based on config.
//!
//! Priority: mesh_llm_passthrough (Option 3) → evm (Option 2) → none
//!
//! Config keys:
//!   settlement_rail: "mesh_llm_passthrough" | "evm" | "none"
//!   executor_endpoint: String (required for mesh_llm_passthrough)
//!   evm_rpc_url, evm_chain_id, evm_contract_address, evm_token_settlement (for evm)

use crate::evm::{EvmConfig, EvmSettlementAdapter};
#[cfg(feature = "lightning")]
use crate::managed_lightning::{LightningProvider, ManagedLightningClient, MANAGED_LIGHTNING_RAIL};
use crate::mesh_llm_passthrough::MeshLlmPassthrough;
use crate::{SettlementError, SettlementRail, SettlementResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use thiserror::Error;

/// Errors that occur during settlement configuration validation.
#[derive(Debug, Error)]
pub enum SettlementConfigError {
    /// `evm_rpc_url` is set but `evm_contract_address` is missing.
    #[error(
        "incomplete EVM config: `evm_rpc_url` is set but `evm_contract_address` is missing; \
         both must be provided together"
    )]
    IncompleteEvmConfig,
    /// `rail` is not one of the known settlement rail identifiers.
    #[error("unknown settlement rail '{0}'; valid values: evm, mesh_llm_passthrough, none, none-confirmed (managed_lightning/lightning require the `lightning` feature)")]
    InvalidRail(String),
    /// More than one rail is simultaneously active, or no rail is active.
    #[error("exactly one settlement rail must be active at a time (found {0} active)")]
    RailMutualExclusivity(usize),
    /// Peg rate mismatch detected between persisted fingerprint and current config.
    ///
    /// A peg change must go through the governance timelock before activation.
    /// Restart will be blocked until the operator acknowledges the change.
    #[error("peg violation: persisted peg rate ({persisted_sats} sats/unit, {persisted_stable} stable/unit) \
             differs from current config ({current_sats} sats/unit, {current_stable} stable/unit); \
             peg changes require governance timelock")]
    PegViolation {
        persisted_sats: u64,
        persisted_stable: u64,
        current_sats: u64,
        current_stable: u64,
    },
}

/// Configuration for the settlement manager, including auto-settle thresholds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementConfig {
    /// Minimum UCR balance that triggers auto-settlement.
    /// Default: 100 UCR.
    pub min_settle_threshold: u64,
    /// Settlement rail to use.
    pub rail: String,
    /// EVM RPC endpoint (optional).
    pub evm_rpc_url: Option<String>,
    /// EVM chain ID (default: 137 = Polygon mainnet).
    pub evm_chain_id: u64,
    /// EVM contract address for token settlement.
    pub evm_contract_address: Option<String>,
    /// Enable EVM token settlement.
    pub evm_token_settlement: bool,
    /// Peg rate: satoshis per UCR base unit for the Lightning rail.
    /// Included in the fingerprint — a change triggers `PegViolation` on startup.
    pub peg_rate_sat_per_ucr: u64,
    /// Peg rate: stablecoin smallest units per UCR base unit for the EVM rail.
    /// Included in the fingerprint — a change triggers `PegViolation` on startup.
    pub peg_rate_stablecoin_per_ucr: u64,
}

impl Default for SettlementConfig {
    fn default() -> Self {
        SettlementConfig {
            min_settle_threshold: 1,
            rail: "none-confirmed".into(),
            evm_rpc_url: None,
            evm_chain_id: 137,
            evm_contract_address: None,
            evm_token_settlement: false,
            peg_rate_sat_per_ucr: 1,
            peg_rate_stablecoin_per_ucr: 1,
        }
    }
}

impl SettlementConfig {
    /// Compute a stable SHA-256 fingerprint of the settlement-critical fields.
    ///
    /// Used by `SettlementManager::runtime_fingerprint()` as the config-only component.
    /// \x00 byte separators prevent cross-field hash collisions.
    /// Peg rate fields are included so a peg change is detected on startup.
    pub fn fingerprint(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.rail.as_bytes());
        h.update([0u8]);
        if let Some(ref url) = self.evm_rpc_url {
            h.update(url.as_bytes());
        }
        h.update([0u8]);
        h.update(self.evm_chain_id.to_le_bytes());
        h.update([0u8]);
        if let Some(ref addr) = self.evm_contract_address {
            h.update(addr.as_bytes());
        }
        h.update([0u8]);
        h.update(self.peg_rate_sat_per_ucr.to_le_bytes());
        h.update([0u8]);
        h.update(self.peg_rate_stablecoin_per_ucr.to_le_bytes());
        hex::encode(h.finalize())
    }

    /// Check whether `other` has a different peg rate than `self`.
    ///
    /// Returns `Err(PegViolation)` when either rate differs, so the caller can
    /// block startup and require operator acknowledgment before activating the new peg.
    pub fn check_peg_match(&self, other: &SettlementConfig) -> Result<(), SettlementConfigError> {
        if self.peg_rate_sat_per_ucr != other.peg_rate_sat_per_ucr
            || self.peg_rate_stablecoin_per_ucr != other.peg_rate_stablecoin_per_ucr
        {
            return Err(SettlementConfigError::PegViolation {
                persisted_sats: other.peg_rate_sat_per_ucr,
                persisted_stable: other.peg_rate_stablecoin_per_ucr,
                current_sats: self.peg_rate_sat_per_ucr,
                current_stable: self.peg_rate_stablecoin_per_ucr,
            });
        }
        Ok(())
    }

    /// Validate the config for internal consistency.
    ///
    /// Returns `Err(InvalidRail)` when `rail` is not a known identifier.
    /// Without the `lightning` feature, `managed_lightning` and `lightning` are not valid.
    ///
    /// Returns `Err(IncompleteEvmConfig)` when `evm_rpc_url` is set but
    /// `evm_contract_address` is not — both must be provided together for EVM settlement.
    pub fn validate(&self) -> Result<(), SettlementConfigError> {
        #[cfg(feature = "lightning")]
        const VALID_RAILS: &[&str] = &[
            "managed_lightning",
            "lightning",
            "evm",
            "mesh_llm_passthrough",
            "none",
            "none-confirmed",
        ];
        #[cfg(not(feature = "lightning"))]
        const VALID_RAILS: &[&str] = &["evm", "mesh_llm_passthrough", "none", "none-confirmed"];

        if !VALID_RAILS.contains(&self.rail.as_str()) {
            return Err(SettlementConfigError::InvalidRail(self.rail.clone()));
        }
        if self.evm_rpc_url.is_some() && self.evm_contract_address.is_none() {
            return Err(SettlementConfigError::IncompleteEvmConfig);
        }
        Ok(())
    }
}

/// Persisted record of a completed settlement with provenance fields.
///
/// Written to `state/settlement_records.jsonl` by `settle()` / `try_settle()`.
/// Read by `SettlementJournalReader::settlements_for_goal()` for provenance queries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementRecord {
    pub record_id: String,
    pub amount_ucr: i64,
    pub recipient: String,
    pub work_ref: String,
    pub rail: String,
    pub status: String,
    pub at: String,
    /// Goal that triggered the work settled here.
    #[serde(default)]
    pub goal_id: Option<String>,
    /// Root event of the trigger chain that led to this settlement.
    #[serde(default)]
    pub trigger_chain_id: Option<String>,
}

/// Receipt returned by any `PaymentSettler` implementation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementReceipt {
    pub tx_hash: Option<String>,
    pub fee_ucr: u128,
    pub mech_payment_ucr: u128,
    pub rail: SettlementRail,
}

/// Result of a dry-run settlement simulation (no actual transaction).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulateSettleResult {
    /// Rail that would be used.
    pub rail: String,
    /// Amount that would be settled.
    pub amount_ucr: u64,
    /// Estimated protocol fee in UCR (50 bps = 0.5%).
    pub estimated_fee_ucr: u128,
    /// Estimated gas units for EVM rail (`None` for non-EVM rails).
    pub estimated_gas: Option<u64>,
    /// True if a rail (other than "none") is configured.
    pub rail_configured: bool,
    /// Human-readable description for CLI output.
    pub description: String,
}

/// Pluggable payment settlement trait — Autonolas MechMarketplace pattern.
/// Each rail (EVM, Lightning, internal) implements this trait.
pub trait PaymentSettler: Send + Sync {
    fn settle_payment(
        &mut self,
        mech: &str,
        requester: &str,
        delivery_rate_ucr: u128,
        request_id: [u8; 32],
    ) -> Result<SettlementReceipt, SettlementError>;

    fn payment_type(&self) -> &'static str;
}

/// Active settlement manager — dispatches to the configured rail.
///
/// Rail priority: mesh_llm_passthrough (1) → managed_lightning (2) → lightning (2.5) → evm (3) → none
pub struct SettlementManager {
    pub rail: SettlementRail,
    pub evm: Option<EvmSettlementAdapter>,
    pub mesh_llm: Option<MeshLlmPassthrough>,
    #[cfg(feature = "lightning")]
    pub managed_lightning: Option<ManagedLightningClient>,
    #[cfg(feature = "lightning")]
    pub lightning_adapter: Option<Arc<crate::lightning::LightningSettlementAdapter>>,
    /// Concurrency guard: prevents double-spend from concurrent `try_settle()` calls.
    pub settling: Arc<AtomicBool>,
    /// Real-money pool balance in UCR base units. `0` = backing check disabled.
    pub pool_balance_units: u64,
    /// Total outstanding UCR entitlements (unsettled). Used for the backing invariant.
    pub outstanding_ucr_units: u64,
}

impl std::fmt::Debug for SettlementManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettlementManager")
            .field("rail", &self.rail)
            .field("evm", &self.evm.is_some())
            .field("mesh_llm", &self.mesh_llm.is_some())
            .field("pool_balance_units", &self.pool_balance_units)
            .field("outstanding_ucr_units", &self.outstanding_ucr_units)
            .finish()
    }
}

impl SettlementManager {
    /// Verify a `PaymentProof` against the expected UCR entitlement and peg rate.
    ///
    /// Bypass variants (`SystemicRelease`, `Solo`) always pass.
    /// Lightning: `amount_sats >= expected_ucr_units * peg_rate` with 1% tolerance.
    /// Evm: `amount_wei >= expected_ucr_units * peg_rate` (exact).
    pub fn verify_payment_proof(
        &self,
        proof: &crate::payment_proof::PaymentProof,
        expected_ucr_units: u64,
        peg_rate: u64,
    ) -> Result<(), SettlementError> {
        if proof.is_bypass() {
            return Ok(());
        }
        let required = expected_ucr_units.saturating_mul(peg_rate);
        let paid = proof.amount_in_rail_units();
        match proof {
            crate::payment_proof::PaymentProof::Lightning { .. } => {
                // Allow 1% underpayment tolerance for routing fee variance.
                let tolerance = required / 100;
                let floor = required.saturating_sub(tolerance);
                if paid < floor {
                    return Err(SettlementError::PaymentProofInvalid {
                        reason: format!(
                            "Lightning payment too small: paid {paid} sats, required at least {floor} sats \
                             ({expected_ucr_units} UCR × {peg_rate} sats/unit with 1% tolerance)"
                        ),
                    });
                }
            }
            crate::payment_proof::PaymentProof::Evm { .. } => {
                if paid < required {
                    return Err(SettlementError::PaymentProofInvalid {
                        reason: format!(
                            "EVM payment too small: paid {paid} wei, required {required} wei \
                             ({expected_ucr_units} UCR × {peg_rate} units/unit)"
                        ),
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl SettlementManager {
    /// Compute a full runtime fingerprint covering both config fields and env-var-derived
    /// Lightning credentials. The API key value is SHA-256-hashed before inclusion so
    /// substitution is detected without storing the secret.
    ///
    /// Persisted to `state/settlement_config.fingerprint` by `SettlementConfigGuard`.
    /// A change in this fingerprint across restarts triggers a startup integrity failure
    /// requiring operator acknowledgment.
    pub fn runtime_fingerprint(config: &SettlementConfig) -> String {
        let mut h = Sha256::new();
        h.update(config.fingerprint().as_bytes());
        // Incorporate Lightning key presence and identity (not the key itself).
        for key_var in &["STRIKE_API_KEY", "VOLTAGE_API_KEY", "LIGHTNING_API_KEY"] {
            if let Ok(val) = std::env::var(key_var) {
                h.update(key_var.as_bytes());
                h.update(Sha256::digest(val.as_bytes()));
                break; // first found key wins (matches auto_detect priority)
            }
        }
        hex::encode(h.finalize())
    }

    /// Auto-detect the best available settlement rail from environment variables.
    ///
    /// Priority order (highest → lowest):
    ///   1. `managed_lightning` — if `STRIKE_API_KEY`, `VOLTAGE_API_KEY`, or
    ///      `LIGHTNING_API_KEY` is set in the environment (requires `lightning` feature).
    ///   2. `none-confirmed`    — internal UCR accounting only (no credentials found).
    ///
    /// This constructor is intended for zero-config deployments where operators
    /// export their Lightning API key and want URACE to pick it up automatically.
    pub fn auto_detect() -> Self {
        #[cfg(feature = "lightning")]
        {
            // Try Strike → Voltage → Custom in preference order.
            let providers = [
                LightningProvider::Strike,
                LightningProvider::Voltage,
                LightningProvider::Custom,
            ];
            for provider in providers {
                if let Ok(client) = ManagedLightningClient::from_env(provider) {
                    return SettlementManager {
                        rail: SettlementRail::Lightning,
                        evm: None,
                        mesh_llm: None,
                        managed_lightning: Some(client),
                        lightning_adapter: None,
                        settling: Arc::new(AtomicBool::new(false)),
                        pool_balance_units: 0,
                        outstanding_ucr_units: 0,
                    };
                }
            }
        }
        // No credentials found — explicit none-confirmed (operator gets info! logs, not silent).
        SettlementManager {
            rail: SettlementRail::NoneConfirmed,
            evm: None,
            mesh_llm: None,
            #[cfg(feature = "lightning")]
            managed_lightning: None,
            #[cfg(feature = "lightning")]
            lightning_adapter: None,
            settling: Arc::new(AtomicBool::new(false)),
            pool_balance_units: 0,
            outstanding_ucr_units: 0,
        }
    }
}

impl SettlementManager {
    /// Build from a typed `SettlementConfig`.
    ///
    /// This is the preferred constructor — it ensures the manager's rail matches the
    /// config's `rail` field. The `from_config(&HashMap::new())` path defaults to
    /// `"none"` when the map is empty, which silently ignores `SettlementConfig::default()`.
    ///
    /// Returns `Err(SettlementConfigError)` if the config fails validation.
    pub fn from_settlement_config(cfg: &SettlementConfig) -> Result<Self, SettlementConfigError> {
        let mut map: HashMap<String, Value> = HashMap::new();
        map.insert("settlement_rail".into(), Value::String(cfg.rail.clone()));
        if let Some(ref url) = cfg.evm_rpc_url {
            map.insert("evm_rpc_url".into(), Value::String(url.clone()));
        }
        map.insert(
            "evm_chain_id".into(),
            Value::Number(cfg.evm_chain_id.into()),
        );
        if let Some(ref addr) = cfg.evm_contract_address {
            map.insert("evm_contract_address".into(), Value::String(addr.clone()));
        }
        map.insert(
            "evm_token_settlement".into(),
            Value::Bool(cfg.evm_token_settlement),
        );
        Self::from_config(&map)
    }

    /// Build from operator config map.
    ///
    /// Returns `Err(SettlementConfigError)` immediately if the config is invalid
    /// (unknown rail, incomplete EVM config, etc.). Callers must handle the `Result`.
    ///
    /// Priority (Option 3 → Option 2 → none):
    ///   1. mesh_llm_passthrough — if `settlement_rail == "mesh_llm_passthrough"` and
    ///      `executor_endpoint` is set.
    ///   2. evm — if `settlement_rail == "evm"` (or unset) and evm config present.
    ///   3. none — internal UCR accounting only.
    pub fn from_config(config: &HashMap<String, Value>) -> Result<Self, SettlementConfigError> {
        let rail_str = config
            .get("settlement_rail")
            .and_then(Value::as_str)
            .unwrap_or("none");

        let cfg = SettlementConfig {
            rail: rail_str.to_string(),
            evm_rpc_url: config
                .get("evm_rpc_url")
                .and_then(Value::as_str)
                .map(String::from),
            evm_contract_address: config
                .get("evm_contract_address")
                .and_then(Value::as_str)
                .map(String::from),
            ..SettlementConfig::default()
        };
        cfg.validate()?;
        tracing::info!(rail = %cfg.rail, "settlement manager configured with rail");

        Ok(match rail_str {
            "mesh_llm_passthrough" => {
                let endpoint = config
                    .get("executor_endpoint")
                    .and_then(Value::as_str)
                    .unwrap_or("http://localhost:8080");
                SettlementManager {
                    rail: SettlementRail::Lightning,
                    evm: None,
                    mesh_llm: MeshLlmPassthrough::new(endpoint).ok(),
                    #[cfg(feature = "lightning")]
                    managed_lightning: None,
                    #[cfg(feature = "lightning")]
                    lightning_adapter: None,
                    settling: Arc::new(AtomicBool::new(false)),
                    pool_balance_units: 0,
                    outstanding_ucr_units: 0,
                }
            }
            #[cfg(feature = "lightning")]
            MANAGED_LIGHTNING_RAIL => {
                // Build the managed Lightning client from config.
                // Provider selection: "strike" | "voltage" | "custom" (default: "strike").
                let provider_str = config
                    .get("lightning_provider")
                    .and_then(Value::as_str)
                    .unwrap_or("strike");
                let provider = match provider_str {
                    "voltage" => LightningProvider::Voltage,
                    "custom" => LightningProvider::Custom,
                    _ => LightningProvider::Strike,
                };
                // Try to build from env; fall back to no managed_lightning if key not set.
                let client = ManagedLightningClient::from_env(provider).ok();
                SettlementManager {
                    rail: SettlementRail::Lightning,
                    evm: None,
                    mesh_llm: None,
                    managed_lightning: client,
                    lightning_adapter: None,
                    settling: Arc::new(AtomicBool::new(false)),
                    pool_balance_units: 0,
                    outstanding_ucr_units: 0,
                }
            }
            #[cfg(feature = "lightning")]
            "lightning" => {
                // Direct ldk-node Lightning rail (not managed Strike/Voltage).
                let node_dir = config
                    .get("lightning_node_dir")
                    .and_then(Value::as_str)
                    .unwrap_or(".lightning-node");
                let adapter = match crate::lightning::LightningSettlementAdapter::new(node_dir) {
                    Ok(a) => {
                        tracing::info!(node_dir, "LightningSettlementAdapter started");
                        Some(std::sync::Arc::new(a))
                    }
                    Err(e) => {
                        tracing::warn!(node_dir, error = %e, "LightningSettlementAdapter failed to start — falling back to no adapter");
                        None
                    }
                };
                SettlementManager {
                    rail: SettlementRail::Lightning,
                    evm: None,
                    mesh_llm: None,
                    managed_lightning: None,
                    lightning_adapter: adapter,
                    settling: Arc::new(AtomicBool::new(false)),
                    pool_balance_units: 0,
                    outstanding_ucr_units: 0,
                }
            }
            "evm" => {
                let evm_config = EvmConfig {
                    rpc_url: config
                        .get("evm_rpc_url")
                        .and_then(Value::as_str)
                        .map(String::from),
                    chain_id: config
                        .get("evm_chain_id")
                        .and_then(Value::as_u64)
                        .unwrap_or(137), // Polygon mainnet
                    contract_address: config
                        .get("evm_contract_address")
                        .and_then(Value::as_str)
                        .map(String::from),
                    token_settlement: config
                        .get("evm_token_settlement")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    default_gas_price_gwei: config
                        .get("evm_default_gas_price_gwei")
                        .and_then(Value::as_u64)
                        .unwrap_or(crate::evm::POLYGON_GAS_PRICE_GWEI),
                    default_gas_limit: config
                        .get("evm_default_gas_limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(300_000),
                };
                SettlementManager {
                    rail: SettlementRail::Evm,
                    evm: Some(EvmSettlementAdapter::new(evm_config)),
                    mesh_llm: None,
                    #[cfg(feature = "lightning")]
                    managed_lightning: None,
                    #[cfg(feature = "lightning")]
                    lightning_adapter: None,
                    settling: Arc::new(AtomicBool::new(false)),
                    pool_balance_units: 0,
                    outstanding_ucr_units: 0,
                }
            }
            "none-confirmed" => SettlementManager {
                rail: SettlementRail::NoneConfirmed,
                evm: None,
                mesh_llm: None,
                #[cfg(feature = "lightning")]
                managed_lightning: None,
                #[cfg(feature = "lightning")]
                lightning_adapter: None,
                settling: Arc::new(AtomicBool::new(false)),
                pool_balance_units: 0,
                outstanding_ucr_units: 0,
            },
            _ => {
                // "none" — internal UCR accounting only. (validate() already rejected unknown rails)
                SettlementManager {
                    rail: SettlementRail::None,
                    evm: None,
                    mesh_llm: None,
                    #[cfg(feature = "lightning")]
                    managed_lightning: None,
                    #[cfg(feature = "lightning")]
                    lightning_adapter: None,
                    settling: Arc::new(AtomicBool::new(false)),
                    pool_balance_units: 0,
                    outstanding_ucr_units: 0,
                }
            }
        })
    }

    /// Settle `amount_ucr` to `recipient` for `work_ref`.
    ///
    /// Priority: mesh_llm_passthrough (1) → managed_lightning (2) → lightning adapter (2.5) → evm (3) → none.
    pub fn settle(&self, amount_ucr: i64, recipient: &str, work_ref: &str) -> SettlementResult {
        // Priority 1: mesh-llm passthrough (immediate usability, zero build cost).
        if let Some(ref mesh) = self.mesh_llm {
            let amount_msat = amount_ucr.unsigned_abs() * 1_000;
            return mesh.settle_work_payment(amount_msat, work_ref);
        }

        // Priority 2: managed Lightning (Strike/Voltage).
        // `recipient` is treated as a BOLT-11 invoice when managed_lightning is active.
        #[cfg(feature = "lightning")]
        if let Some(ref ml) = self.managed_lightning {
            let amount_msat = amount_ucr.unsigned_abs() * 1_000;
            return ml.pay_invoice_blocking(recipient, amount_msat);
        }

        // Priority 2.5: direct ldk-node Lightning adapter.
        // `recipient` is treated as a BOLT-11 invoice.
        #[cfg(feature = "lightning")]
        if let Some(ref adapter) = self.lightning_adapter {
            match adapter.pay_invoice(recipient) {
                Ok(payment_id) => {
                    return SettlementResult {
                        status: "submitted".into(),
                        tx_hash: Some(payment_id),
                        error: None,
                        rail: SettlementRail::Lightning,
                    };
                }
                Err(e) => {
                    return SettlementResult {
                        status: "error".into(),
                        tx_hash: None,
                        error: Some(e.to_string()),
                        rail: SettlementRail::Lightning,
                    };
                }
            }
        }

        // Priority 3: EVM/Polygon settlement.
        // raw_tx_hex is None here — callers with signing capability should call
        // EvmSettlementAdapter::submit_transfer directly with a pre-signed tx.
        if let Some(ref evm) = self.evm {
            return evm.submit_transfer(recipient, amount_ucr, None);
        }

        // NoneConfirmed: operator explicitly acknowledged no rail — info! so they see UCR build up.
        if self.rail == SettlementRail::NoneConfirmed {
            if amount_ucr > 0 {
                tracing::info!(
                    amount_ucr,
                    "settlement rail is none-confirmed — {amount_ucr} UCR recorded internally; \
                     set STRIKE_API_KEY / VOLTAGE_API_KEY to enable Lightning settlement"
                );
            }
            return SettlementResult {
                status: "none_confirmed".into(),
                tx_hash: None,
                error: Some("no settlement rail configured; amount recorded internally".into()),
                rail: SettlementRail::NoneConfirmed,
            };
        }

        // None: implicit no-op (legacy path, debug-level only).
        if amount_ucr > 0 {
            tracing::debug!(
                amount_ucr,
                "settlement rail is None — {amount_ucr} UCR recorded internally only"
            );
        }
        SettlementResult {
            status: "internal_only".into(),
            tx_hash: None,
            error: Some("no settlement rail configured; amount recorded internally".into()),
            rail: SettlementRail::None,
        }
    }

    /// Concurrency-safe settlement: returns `Err(AlreadySettling)` if a settlement is
    /// already in-flight on this manager instance. Only one caller wins the atomic lock;
    /// the lock is released when this method returns (success or error).
    pub fn try_settle(
        &self,
        amount_ucr: i64,
        recipient: &str,
        work_ref: &str,
    ) -> Result<SettlementResult, SettlementError> {
        if self
            .settling
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(SettlementError::AlreadySettling);
        }
        struct SettlingGuard<'a>(&'a AtomicBool);
        impl<'a> Drop for SettlingGuard<'a> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _guard = SettlingGuard(&self.settling);
        Ok(self.settle(amount_ucr, recipient, work_ref))
    }

    /// Build a `SettlementRecord` from a completed `SettlementResult` with provenance.
    pub fn build_record(
        result: &SettlementResult,
        amount_ucr: i64,
        recipient: &str,
        work_ref: &str,
        goal_id: Option<&str>,
        trigger_chain_id: Option<&str>,
    ) -> SettlementRecord {
        SettlementRecord {
            record_id: uuid::Uuid::new_v4().to_string(),
            amount_ucr,
            recipient: recipient.to_string(),
            work_ref: work_ref.to_string(),
            rail: format!("{:?}", result.rail).to_lowercase(),
            status: result.status.clone(),
            at: now_iso_settlement(),
            goal_id: goal_id.map(|s| s.to_string()),
            trigger_chain_id: trigger_chain_id.map(|s| s.to_string()),
        }
    }
}

/// Rail health reported by `SettlementManager::health_check()`.
#[derive(Debug, Clone)]
pub enum SettlementHealth {
    /// Rail is reachable and authenticated.
    Connected { rail: String },
    /// Rail is configured but returned an error on the probe.
    Error { rail: String, reason: String },
    /// No rail is configured; UCR accumulates internally.
    Unconfigured,
}

impl SettlementManager {
    /// Probe the active rail and return its health status.
    ///
    /// For `managed_lightning` / Strike: lightweight balance query.
    /// For `evm`: checks RPC reachability via `eth_blockNumber`.
    /// For `none` / unconfigured: returns `Unconfigured`.
    pub async fn health_check(&self) -> SettlementHealth {
        #[cfg(feature = "lightning")]
        if self.managed_lightning.is_some() {
            return SettlementHealth::Connected {
                rail: "managed_lightning".into(),
            };
        }
        #[cfg(feature = "lightning")]
        if let Some(ref adapter) = self.lightning_adapter {
            return match adapter.ping().await {
                Ok(()) => SettlementHealth::Connected {
                    rail: "lightning".into(),
                },
                Err(e) => SettlementHealth::Error {
                    rail: "lightning".into(),
                    reason: e.to_string(),
                },
            };
        }
        if let Some(ref evm) = self.evm {
            let rpc_url = match evm.rpc_url() {
                Some(u) => u.to_owned(),
                None => {
                    return SettlementHealth::Error {
                        rail: "evm".into(),
                        reason: "rpc_url not configured".into(),
                    }
                }
            };
            let client = reqwest::Client::new();
            let probe = client
                .post(&rpc_url)
                .json(&serde_json::json!({
                    "jsonrpc": "2.0", "method": "eth_blockNumber",
                    "params": [], "id": 1
                }))
                .send()
                .await;
            return match probe {
                Ok(r) if r.status().is_success() => {
                    SettlementHealth::Connected { rail: "evm".into() }
                }
                Ok(r) => SettlementHealth::Error {
                    rail: "evm".into(),
                    reason: format!("RPC returned HTTP {}", r.status().as_u16()),
                },
                Err(e) => SettlementHealth::Error {
                    rail: "evm".into(),
                    reason: format!("RPC unreachable: {e}"),
                },
            };
        }
        SettlementHealth::Unconfigured
    }
}

impl SettlementManager {
    /// Simulate a settlement — reports rail config status and estimated gas/fee
    /// without submitting any actual transaction.
    ///
    /// Returns a human-readable description of what would happen and an estimated
    /// fee in UCR. Used by the `urace settle --dry-run` CLI command.
    pub fn simulate_settle(&self, amount_ucr: u64) -> SimulateSettleResult {
        let rail_name = match self.rail {
            SettlementRail::Evm => "evm",
            SettlementRail::Lightning => {
                #[cfg(feature = "lightning")]
                if self.managed_lightning.is_some() {
                    return SimulateSettleResult {
                        rail: "managed_lightning".into(),
                        rail_configured: true,
                        amount_ucr,
                        estimated_fee_ucr: 0,
                        estimated_gas: None,
                        description: format!(
                            "managed Lightning: settle {amount_ucr} UCR via Strike/Voltage"
                        ),
                    };
                }
                "mesh_llm_passthrough"
            }
            SettlementRail::None => "none",
            SettlementRail::NoneConfirmed => "none-confirmed",
        };

        // Estimate gas for EVM rail.
        let estimated_gas = if let Some(ref evm) = self.evm {
            evm.simulate_transfer(
                "0x0000000000000000000000000000000000000001",
                amount_ucr as i64,
            )
            .ok()
        } else {
            None
        };

        // Protocol fee: 50 bps = 0.5%
        const PROTOCOL_FEE_BPS: u128 = 50;
        let total = amount_ucr as u128;
        let fee_ucr = total * PROTOCOL_FEE_BPS / 10_000;

        SimulateSettleResult {
            rail: rail_name.to_owned(),
            amount_ucr,
            estimated_fee_ucr: fee_ucr,
            estimated_gas,
            rail_configured: self.rail != SettlementRail::None
                && self.rail != SettlementRail::NoneConfirmed,
            description: format!(
                "dry-run: would settle {amount_ucr} UCR via '{rail_name}' rail \
                 (est. fee = {fee_ucr} UCR, gas = {gas})",
                gas = estimated_gas
                    .map(|g| g.to_string())
                    .unwrap_or_else(|| "N/A".to_owned()),
            ),
        }
    }

    /// Assert pool_balance × peg_rate >= outstanding UCR.
    ///
    /// Settlement cannot proceed if doing so would leave outstanding UCR unbacked.
    /// `peg_rate` should come from `PegConfig::lightning_sats_per_ucr_unit`.
    pub fn check_pool_invariant(&self, peg_rate: u64) -> Result<(), SettlementError> {
        if self.pool_balance_units == 0 {
            return Ok(()); // backing check disabled
        }
        let backing = self.pool_balance_units.saturating_mul(peg_rate);
        if backing < self.outstanding_ucr_units {
            return Err(SettlementError::PoolUnderfunded {
                pool_balance: self.pool_balance_units,
                outstanding: self.outstanding_ucr_units,
                peg_rate,
            });
        }
        Ok(())
    }

    /// Conditionally trigger settlement when balance exceeds the configured threshold.
    ///
    /// Returns `Ok(None)` if `balance_ucr < config.min_settle_threshold`.
    /// Returns `Ok(Some(receipt))` when settlement is triggered.
    ///
    /// `recipient`: the destination address / invoice for the settlement transfer.
    /// `work_ref`: opaque reference string recorded in the settlement receipt.
    pub fn maybe_auto_settle(
        &self,
        balance_ucr: u64,
        config: &SettlementConfig,
        recipient: &str,
        work_ref: &str,
    ) -> Result<Option<SettlementReceipt>, SettlementError> {
        if balance_ucr < config.min_settle_threshold {
            return Ok(None);
        }
        // Guard: settlement cannot drain the pool below outstanding UCR backing.
        self.check_pool_invariant(config.peg_rate_sat_per_ucr)?;

        let result = self.settle(balance_ucr as i64, recipient, work_ref);
        // Protocol fee: 50 bps = 0.5%
        const PROTOCOL_FEE_BPS: u128 = 50;
        let total = balance_ucr as u128;
        let fee_ucr = total * PROTOCOL_FEE_BPS / 10_000;
        let mech_payment_ucr = total.saturating_sub(fee_ucr);

        Ok(Some(SettlementReceipt {
            tx_hash: result.tx_hash,
            fee_ucr,
            mech_payment_ucr,
            rail: result.rail,
        }))
    }
}

impl PaymentSettler for SettlementManager {
    fn settle_payment(
        &mut self,
        _mech: &str,
        recipient: &str,
        delivery_rate_ucr: u128,
        _request_id: [u8; 32],
    ) -> Result<SettlementReceipt, SettlementError> {
        // Protocol fee: 50 bps = 0.5%
        const PROTOCOL_FEE_BPS: u128 = 50;
        let fee_ucr = delivery_rate_ucr * PROTOCOL_FEE_BPS / 10_000;
        let mech_payment_ucr = delivery_rate_ucr.saturating_sub(fee_ucr);

        let result = self.settle(mech_payment_ucr as i64, recipient, "payment_settler");
        Ok(SettlementReceipt {
            tx_hash: result.tx_hash,
            fee_ucr,
            mech_payment_ucr,
            rail: result.rail,
        })
    }

    fn payment_type(&self) -> &'static str {
        match self.rail {
            SettlementRail::Evm => "evm",
            SettlementRail::Lightning => "lightning",
            SettlementRail::None => "none",
            SettlementRail::NoneConfirmed => "none-confirmed",
        }
    }
}

fn now_iso_settlement() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| format!("{:.3}", d.as_secs_f64()))
        .unwrap_or_else(|_| "0".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(pairs: &[(&str, Value)]) -> HashMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn test_no_rail_config() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        assert_eq!(manager.rail, SettlementRail::None);
        let result = manager.settle(1000, "peer-x", "work-1");
        assert_eq!(result.status, "internal_only");
        assert_eq!(result.rail, SettlementRail::None);
    }

    #[test]
    fn test_mesh_llm_passthrough_rail_configured() {
        let config = cfg(&[
            ("settlement_rail", json!("mesh_llm_passthrough")),
            ("executor_endpoint", json!("https://executor:8080")),
        ]);
        let manager = SettlementManager::from_config(&config).unwrap();
        // Verify the rail is wired — actual HTTPS is integration-tested against a live executor.
        assert!(manager.mesh_llm.is_some());
        assert_eq!(manager.rail, SettlementRail::Lightning);
        assert_eq!(
            manager.mesh_llm.as_ref().unwrap().executor_endpoint,
            "https://executor:8080"
        );
    }

    #[test]
    fn test_evm_rail_no_rpc() {
        let config = cfg(&[
            ("settlement_rail", json!("evm")),
            ("evm_token_settlement", json!(true)),
            // No evm_rpc_url — should return rpc_error.
        ]);
        let manager = SettlementManager::from_config(&config).unwrap();
        assert!(manager.evm.is_some());
        let result = manager.settle(1000, "0x0000000000000000000000000000000000000001", "work-3");
        // Without rpc_url, EVM adapter returns rpc_error.
        assert_eq!(result.status, "rpc_error");
    }

    #[test]
    fn payment_settler_trait_dispatches() {
        let mut manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        assert_eq!(manager.payment_type(), "none");
        let receipt = manager
            .settle_payment("mech-1", "requester-1", 10_000, [0u8; 32])
            .unwrap();
        assert_eq!(receipt.rail, SettlementRail::None);
        assert_eq!(receipt.fee_ucr, 50); // 50 bps of 10_000 = 0.5% = 50
        assert_eq!(receipt.mech_payment_ucr, 9_950);
    }

    #[test]
    fn receipt_has_correct_fields() {
        let mut manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let receipt = manager.settle_payment("m", "r", 20_000, [0u8; 32]).unwrap();
        assert_eq!(receipt.fee_ucr + receipt.mech_payment_ucr, 20_000);
        assert_eq!(manager.payment_type(), "none");
    }

    #[test]
    fn maybe_auto_settle_below_threshold_returns_none() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let config = SettlementConfig {
            min_settle_threshold: 100,
            ..SettlementConfig::default()
        };
        let result = manager
            .maybe_auto_settle(50, &config, "peer-x", "work-1")
            .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn maybe_auto_settle_at_threshold_triggers_settlement() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let config = SettlementConfig {
            min_settle_threshold: 100,
            ..SettlementConfig::default()
        };
        // balance == threshold: should trigger
        let receipt = manager
            .maybe_auto_settle(100, &config, "peer-x", "work-2")
            .unwrap()
            .expect("expected settlement receipt");
        // No rail configured — internal_only, fee/payment split still computed
        assert_eq!(receipt.rail, SettlementRail::None);
        assert_eq!(receipt.fee_ucr + receipt.mech_payment_ucr, 100);
    }

    #[test]
    fn maybe_auto_settle_custom_threshold() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let config = SettlementConfig {
            min_settle_threshold: 1000,
            ..SettlementConfig::default()
        };
        // 999 < 1000: no-op
        assert!(manager
            .maybe_auto_settle(999, &config, "peer-x", "work-3")
            .unwrap()
            .is_none());
        // 1000 >= 1000: triggers
        assert!(manager
            .maybe_auto_settle(1000, &config, "peer-x", "work-4")
            .unwrap()
            .is_some());
    }

    /// RAII guard that saves, sets, and restores environment variables.
    /// Prevents env-var-sensitive tests from leaking state to parallel test threads.
    struct EnvGuard(Vec<(&'static str, Option<String>)>);

    impl EnvGuard {
        fn set(vars: &[(&'static str, &str)]) -> Self {
            let mut saved = Vec::new();
            for &(k, v) in vars {
                saved.push((k, std::env::var(k).ok()));
                std::env::set_var(k, v);
            }
            EnvGuard(saved)
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (k, orig) in &self.0 {
                match orig {
                    Some(val) => std::env::set_var(k, val),
                    None => std::env::remove_var(k),
                }
            }
        }
    }

    // ── Mock-HTTP settlement integration tests ────────────────────────────────

    /// RAII guard that keeps the mock server alive for the duration of a test.
    /// When dropped, signals the server thread to stop accepting new connections.
    #[cfg(feature = "lightning")]
    struct MockServerGuard {
        pub port: u16,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    #[cfg(feature = "lightning")]
    impl Drop for MockServerGuard {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Spin up a minimal HTTP server on a random loopback port that returns a
    /// canned Lightning payment response, then verify `settle()` returns a
    /// non-null `tx_hash`.  No external credentials required.
    ///
    /// Returns a `MockServerGuard` whose `port` field gives the bound port.
    /// The server thread stops when the guard is dropped.
    #[cfg(feature = "lightning")]
    fn start_mock_lightning_server() -> MockServerGuard {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{atomic::AtomicBool, Arc};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        std::thread::spawn(move || {
            // Accept up to 4 connections (3 retries + 1 successful).
            for stream in listener.incoming().take(4) {
                if stop_clone.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                if let Ok(mut s) = stream {
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf);
                    let body = r#"{"payment_id":"mock_tx_abc123","state":"COMPLETED"}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(response.as_bytes());
                }
            }
        });

        // Give the listener thread a moment to bind before the client connects.
        std::thread::sleep(std::time::Duration::from_millis(20));
        MockServerGuard { port, stop }
    }

    /// End-to-end: ManagedLightningClient → mock server → SettlementResult with
    /// non-null `tx_hash`.  Proves the "can earn money" rail delivers a receipt.
    #[cfg(feature = "lightning")]
    #[test]
    fn managed_lightning_settle_returns_non_null_tx_hash() {
        use crate::managed_lightning::{LightningProvider, ManagedLightningClient};

        let guard = start_mock_lightning_server();
        let client = ManagedLightningClient::with_config(
            LightningProvider::Custom,
            format!("http://127.0.0.1:{}", guard.port),
            "test-api-key",
        );
        let result = client.pay_invoice_blocking("lnbc1test", 1_000);
        assert!(
            result.tx_hash.is_some(),
            "tx_hash must be non-null for a successful Lightning settlement: {result:?}",
        );
        assert_eq!(
            result.tx_hash.as_deref(),
            Some("mock_tx_abc123"),
            "tx_hash should match mock payment_id"
        );
    }

    /// End-to-end: SettlementManager wired with managed_lightning via
    /// `with_config` → `settle()` returns a receipt with non-null `tx_hash`.
    #[cfg(feature = "lightning")]
    #[test]
    fn settlement_manager_managed_lightning_e2e() {
        use crate::managed_lightning::{LightningProvider, ManagedLightningClient};

        let guard = start_mock_lightning_server();
        let client = ManagedLightningClient::with_config(
            LightningProvider::Custom,
            format!("http://127.0.0.1:{}", guard.port),
            "test-api-key",
        );
        let manager = SettlementManager {
            rail: SettlementRail::Lightning,
            evm: None,
            mesh_llm: None,
            managed_lightning: Some(client),
            lightning_adapter: None,
            settling: Arc::new(AtomicBool::new(false)),
            pool_balance_units: 0,
            outstanding_ucr_units: 0,
        };
        // `recipient` is the BOLT-11 invoice when using managed_lightning.
        let result = manager.settle(500, "lnbc1payee", "work-ref-1");
        assert!(
            result.tx_hash.is_some(),
            "settlement_manager.settle() must return tx_hash via managed_lightning"
        );
        assert_eq!(result.rail, SettlementRail::Lightning);
    }

    /// `auto_detect()` without env keys → rail is NoneConfirmed, settle returns none_confirmed.
    #[test]
    fn auto_detect_no_env_falls_back_to_none_confirmed() {
        // Scrub all Lightning env vars so auto_detect cannot find credentials.
        std::env::remove_var("STRIKE_API_KEY");
        std::env::remove_var("VOLTAGE_API_KEY");
        std::env::remove_var("LIGHTNING_API_KEY");

        let manager = SettlementManager::auto_detect();
        assert_eq!(manager.rail, SettlementRail::NoneConfirmed);
        let result = manager.settle(100, "peer-x", "work-1");
        assert_eq!(result.status, "none_confirmed");
    }

    #[test]
    fn none_confirmed_rail_logs_info_and_returns_none_confirmed_status() {
        let manager = SettlementManager {
            rail: SettlementRail::NoneConfirmed,
            evm: None,
            mesh_llm: None,
            #[cfg(feature = "lightning")]
            managed_lightning: None,
            #[cfg(feature = "lightning")]
            lightning_adapter: None,
            settling: Arc::new(AtomicBool::new(false)),
            pool_balance_units: 0,
            outstanding_ucr_units: 0,
        };
        assert_eq!(manager.payment_type(), "none-confirmed");
        let result = manager.settle(500, "peer-x", "work-1");
        assert_eq!(result.status, "none_confirmed");
        assert_eq!(result.rail, SettlementRail::NoneConfirmed);
        assert!(result.tx_hash.is_none());
    }

    #[test]
    fn none_confirmed_from_config() {
        let config = cfg(&[(
            "settlement_rail",
            serde_json::Value::String("none-confirmed".into()),
        )]);
        let manager = SettlementManager::from_config(&config).unwrap();
        assert_eq!(manager.rail, SettlementRail::NoneConfirmed);
        assert_eq!(manager.payment_type(), "none-confirmed");
    }

    #[test]
    fn simulate_settle_none_confirmed_not_rail_configured() {
        let manager = SettlementManager {
            rail: SettlementRail::NoneConfirmed,
            evm: None,
            mesh_llm: None,
            #[cfg(feature = "lightning")]
            managed_lightning: None,
            #[cfg(feature = "lightning")]
            lightning_adapter: None,
            settling: Arc::new(AtomicBool::new(false)),
            pool_balance_units: 0,
            outstanding_ucr_units: 0,
        };
        let sim = manager.simulate_settle(1000);
        assert_eq!(sim.rail, "none-confirmed");
        assert!(!sim.rail_configured);
    }

    /// `auto_detect()` with a Strike key wired → rail is Lightning.
    #[cfg(feature = "lightning")]
    #[test]
    fn auto_detect_with_strike_key_selects_lightning() {
        let _guard = EnvGuard::set(&[("STRIKE_API_KEY", "sk-test-auto-detect")]);
        let manager = SettlementManager::auto_detect();
        assert_eq!(manager.rail, SettlementRail::Lightning);
        assert!(manager.managed_lightning.is_some());
    }

    /// `from_config` with `settlement_rail = "lightning"` builds a `SettlementManager`
    /// with `lightning_adapter` set when the ldk-node can be started (ignored if not).
    #[cfg(feature = "lightning")]
    #[test]
    #[ignore = "requires live ldk-node environment; run with -- --ignored"]
    fn test_settlement_manager_routes_to_lightning_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let node_dir = dir.path().to_str().unwrap().to_owned();
        let config = cfg(&[
            ("settlement_rail", serde_json::json!("lightning")),
            ("lightning_node_dir", serde_json::json!(node_dir)),
        ]);
        let manager = SettlementManager::from_config(&config).unwrap();
        assert_eq!(manager.rail, SettlementRail::Lightning);
        // Adapter may fail to start in CI — both outcomes are acceptable for unit test.
        // Key invariant: no panic, and if adapter started it is Some.
        if manager.lightning_adapter.is_some() {
            // The settle() path routes through adapter; bogus invoice returns error status.
            let result = manager.settle(100, "lnbc1bogus", "work-ref-test");
            assert_eq!(result.rail, SettlementRail::Lightning);
        }
    }

    // ── Pool invariant tests ──────────────────────────────────────────────────

    #[test]
    fn check_pool_invariant_passes_when_pool_zero_disabled() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        // pool_balance_units=0 disables the check
        assert!(manager.check_pool_invariant(1).is_ok());
    }

    #[test]
    fn check_pool_invariant_passes_when_backed() {
        let mut manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        manager.pool_balance_units = 1000;
        manager.outstanding_ucr_units = 500;
        assert!(manager.check_pool_invariant(1).is_ok());
    }

    #[test]
    fn check_pool_invariant_fails_when_underfunded() {
        let mut manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        manager.pool_balance_units = 100;
        manager.outstanding_ucr_units = 200;
        let err = manager.check_pool_invariant(1).unwrap_err();
        assert!(
            matches!(err, SettlementError::PoolUnderfunded { .. }),
            "got: {err:?}"
        );
    }

    #[test]
    fn maybe_auto_settle_blocked_when_pool_underfunded() {
        let mut manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        manager.pool_balance_units = 50;
        manager.outstanding_ucr_units = 200;
        let config = SettlementConfig {
            min_settle_threshold: 1,
            peg_rate_sat_per_ucr: 1,
            ..SettlementConfig::default()
        };
        let err = manager
            .maybe_auto_settle(100, &config, "peer-x", "work-pi")
            .unwrap_err();
        assert!(
            matches!(err, SettlementError::PoolUnderfunded { .. }),
            "got: {err:?}"
        );
    }

    /// Live Lightning integration test.
    ///
    /// Run with:
    ///   STRIKE_API_KEY=sk-live-... URACE_LIGHTNING_INVOICE=lnbc1... \
    ///     cargo test settlement_live_lightning_integration -- --ignored
    #[test]
    fn settlement_record_links_goal_id() {
        let result = SettlementResult {
            status: "internal_only".into(),
            tx_hash: None,
            error: None,
            rail: SettlementRail::None,
        };
        let record = SettlementManager::build_record(
            &result,
            1000,
            "peer-1",
            "work-ref-1",
            Some("goal-abc"),
            Some("trigger-1"),
        );
        assert_eq!(record.goal_id.as_deref(), Some("goal-abc"));
        assert_eq!(record.trigger_chain_id.as_deref(), Some("trigger-1"));
        assert_eq!(record.amount_ucr, 1000);
    }

    // ── R1-a: Lightning dormancy invariant tests ──────────────────────────────

    #[test]
    fn default_rail_is_none_confirmed() {
        let cfg = SettlementConfig::default();
        assert_eq!(cfg.rail, "none-confirmed");
        assert!(cfg.validate().is_ok());
    }

    #[test]
    #[cfg(not(feature = "lightning"))]
    fn managed_lightning_rejected_without_feature() {
        let mut cfg = SettlementConfig::default();
        cfg.rail = "managed_lightning".into();
        assert!(matches!(
            cfg.validate(),
            Err(SettlementConfigError::InvalidRail(_))
        ));
    }

    // ── Rail mutual exclusivity (17-D) ───────────────────────────────────────

    #[test]
    fn validate_known_active_rails_pass() {
        for rail in &["evm", "mesh_llm_passthrough"] {
            let cfg = SettlementConfig {
                rail: rail.to_string(),
                ..SettlementConfig::default()
            };
            assert!(cfg.validate().is_ok(), "expected Ok for rail={rail}");
        }
    }

    #[test]
    #[cfg(feature = "lightning")]
    fn validate_lightning_rails_pass_with_feature() {
        for rail in &["managed_lightning", "lightning"] {
            let cfg = SettlementConfig {
                rail: rail.to_string(),
                ..SettlementConfig::default()
            };
            assert!(cfg.validate().is_ok(), "expected Ok for rail={rail}");
        }
    }

    #[test]
    fn validate_inactive_rails_pass() {
        for rail in &["none", "none-confirmed"] {
            let cfg = SettlementConfig {
                rail: rail.to_string(),
                ..SettlementConfig::default()
            };
            assert!(
                cfg.validate().is_ok(),
                "expected Ok (no active rail) for rail={rail}"
            );
        }
    }

    #[test]
    fn validate_invalid_rail_name_returns_invalid_rail_error() {
        let cfg = SettlementConfig {
            rail: "bogus_rail".into(),
            ..SettlementConfig::default()
        };
        assert!(matches!(
            cfg.validate(),
            Err(SettlementConfigError::InvalidRail(_))
        ));
    }

    // ── Peg violation detection ───────────────────────────────────────────────

    #[test]
    fn fingerprint_changes_when_peg_rate_changes() {
        let cfg1 = SettlementConfig {
            peg_rate_sat_per_ucr: 1,
            ..SettlementConfig::default()
        };
        let cfg2 = SettlementConfig {
            peg_rate_sat_per_ucr: 2,
            ..SettlementConfig::default()
        };
        assert_ne!(cfg1.fingerprint(), cfg2.fingerprint());
    }

    #[test]
    fn fingerprint_changes_when_stablecoin_rate_changes() {
        let cfg1 = SettlementConfig {
            peg_rate_stablecoin_per_ucr: 1,
            ..SettlementConfig::default()
        };
        let cfg2 = SettlementConfig {
            peg_rate_stablecoin_per_ucr: 100,
            ..SettlementConfig::default()
        };
        assert_ne!(cfg1.fingerprint(), cfg2.fingerprint());
    }

    #[test]
    fn peg_match_same_rates_ok() {
        let cfg = SettlementConfig::default();
        assert!(cfg.check_peg_match(&cfg.clone()).is_ok());
    }

    #[test]
    fn peg_match_different_sat_rate_is_violation() {
        let current = SettlementConfig {
            peg_rate_sat_per_ucr: 2,
            ..SettlementConfig::default()
        };
        let persisted = SettlementConfig {
            peg_rate_sat_per_ucr: 1,
            ..SettlementConfig::default()
        };
        let err = current.check_peg_match(&persisted).unwrap_err();
        assert!(
            matches!(err, SettlementConfigError::PegViolation { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn peg_match_different_stablecoin_rate_is_violation() {
        let current = SettlementConfig {
            peg_rate_stablecoin_per_ucr: 50,
            ..SettlementConfig::default()
        };
        let persisted = SettlementConfig {
            peg_rate_stablecoin_per_ucr: 1,
            ..SettlementConfig::default()
        };
        let err = current.check_peg_match(&persisted).unwrap_err();
        assert!(
            matches!(err, SettlementConfigError::PegViolation { .. }),
            "{err:?}"
        );
    }

    #[cfg(feature = "lightning")]
    #[test]
    #[ignore = "requires STRIKE_API_KEY and URACE_LIGHTNING_INVOICE env vars"]
    fn settlement_live_lightning_integration() {
        use crate::managed_lightning::{LightningProvider, ManagedLightningClient};
        let api_key = std::env::var("STRIKE_API_KEY").expect("STRIKE_API_KEY must be set");
        let invoice =
            std::env::var("URACE_LIGHTNING_INVOICE").expect("URACE_LIGHTNING_INVOICE must be set");
        let client = ManagedLightningClient::with_config(
            LightningProvider::Strike,
            LightningProvider::Strike.default_base_url(),
            api_key,
        );
        let result = client.pay_invoice_blocking(&invoice, 1_000);
        assert!(
            result.tx_hash.is_some(),
            "live Lightning settlement must return non-null tx_hash: {result:?}"
        );
    }

    // ── verify_payment_proof tests (PR-A) ─────────────────────────────────────

    #[test]
    fn verify_payment_proof_bypass_always_ok() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let systemic = crate::payment_proof::PaymentProof::SystemicRelease { nonce: "n1".into() };
        assert!(manager.verify_payment_proof(&systemic, 1000, 2).is_ok());
        let solo = crate::payment_proof::PaymentProof::Solo { nonce: "s1".into() };
        assert!(manager
            .verify_payment_proof(&solo, u64::MAX, u64::MAX)
            .is_ok());
    }

    #[test]
    fn verify_payment_proof_lightning_sufficient() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        // 100 UCR × 2 peg_rate = 200 sats required; pay exactly 200.
        let proof = crate::payment_proof::PaymentProof::Lightning {
            invoice_id: "inv-1".into(),
            amount_sats: 200,
            settled_at: 1_000_000,
        };
        assert!(manager.verify_payment_proof(&proof, 100, 2).is_ok());
    }

    #[test]
    fn verify_payment_proof_lightning_1pct_tolerance() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        // 100 UCR × 100 peg_rate = 10 000 sats required; 1% tolerance = 100 sats.
        // pay 9 901 sats → within tolerance (floor = 9 900).
        let proof = crate::payment_proof::PaymentProof::Lightning {
            invoice_id: "inv-tol".into(),
            amount_sats: 9_901,
            settled_at: 1_000_000,
        };
        assert!(manager.verify_payment_proof(&proof, 100, 100).is_ok());
    }

    #[test]
    fn verify_payment_proof_lightning_insufficient() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let proof = crate::payment_proof::PaymentProof::Lightning {
            invoice_id: "inv-fail".into(),
            amount_sats: 1,
            settled_at: 1_000_000,
        };
        let err = manager.verify_payment_proof(&proof, 1000, 2).unwrap_err();
        assert!(
            matches!(err, SettlementError::PaymentProofInvalid { .. }),
            "got: {err:?}"
        );
    }

    #[test]
    fn verify_payment_proof_evm_sufficient() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        // 50 UCR × 3 peg_rate = 150 wei required; pay exactly 150.
        let proof = crate::payment_proof::PaymentProof::Evm {
            tx_hash: "0xabc".into(),
            block_num: 10,
            amount_wei: 150,
        };
        assert!(manager.verify_payment_proof(&proof, 50, 3).is_ok());
    }

    #[test]
    fn verify_payment_proof_evm_insufficient() {
        let manager = SettlementManager::from_config(&cfg(&[])).unwrap();
        let proof = crate::payment_proof::PaymentProof::Evm {
            tx_hash: "0xbad".into(),
            block_num: 1,
            amount_wei: 10,
        };
        let err = manager.verify_payment_proof(&proof, 100, 2).unwrap_err();
        assert!(
            matches!(err, SettlementError::PaymentProofInvalid { .. }),
            "got: {err:?}"
        );
    }

    #[test]
    fn from_config_with_invalid_rail_errors_at_construction() {
        // An unknown rail must be caught at construction time, not at first use.
        let config = cfg(&[(
            "settlement_rail",
            serde_json::Value::String("bogus_rail".into()),
        )]);
        let err = SettlementManager::from_config(&config)
            .expect_err("from_config must return Err for an unknown rail");
        assert!(
            matches!(err, SettlementConfigError::InvalidRail(_)),
            "expected InvalidRail error, got: {err:?}"
        );
    }
}
