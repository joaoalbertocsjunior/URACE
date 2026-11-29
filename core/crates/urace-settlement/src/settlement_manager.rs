//! Dual-rail settlement manager — routes to active rail based on config.
//!
//! Priority: mesh_llm_passthrough (Option 3) → evm (Option 2) → none
//!
//! Config keys:
//!   settlement_rail: "mesh_llm_passthrough" | "evm" | "none"
//!   executor_endpoint: String (required for mesh_llm_passthrough)
//!   evm_rpc_url, evm_chain_id, evm_contract_address, evm_token_settlement (for evm)

use crate::evm::{EvmConfig, EvmSettlementAdapter};
use crate::managed_lightning::{LightningProvider, ManagedLightningClient, MANAGED_LIGHTNING_RAIL};
use crate::mesh_llm_passthrough::MeshLlmPassthrough;
use crate::{SettlementError, SettlementRail, SettlementResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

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
}

impl Default for SettlementConfig {
    fn default() -> Self {
        SettlementConfig {
            min_settle_threshold: 100,
            rail: "none".into(),
            evm_rpc_url: None,
            evm_chain_id: 137,
            evm_contract_address: None,
            evm_token_settlement: false,
        }
    }
}

/// Receipt returned by any `PaymentSettler` implementation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementReceipt {
    pub tx_hash: Option<String>,
    pub fee_ucr: u128,
    pub mech_payment_ucr: u128,
    pub rail: SettlementRail,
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
/// Rail priority: mesh_llm_passthrough (1) → managed_lightning (2) → evm (3) → none
pub struct SettlementManager {
    pub rail: SettlementRail,
    pub evm: Option<EvmSettlementAdapter>,
    pub mesh_llm: Option<MeshLlmPassthrough>,
    pub managed_lightning: Option<ManagedLightningClient>,
}

impl SettlementManager {
    /// Build from operator config map.
    ///
    /// Priority (Option 3 → Option 2 → none):
    ///   1. mesh_llm_passthrough — if `settlement_rail == "mesh_llm_passthrough"` and
    ///      `executor_endpoint` is set.
    ///   2. evm — if `settlement_rail == "evm"` (or unset) and evm config present.
    ///   3. none — internal UCR accounting only.
    pub fn from_config(config: &HashMap<String, Value>) -> Self {
        let rail_str = config
            .get("settlement_rail")
            .and_then(Value::as_str)
            .unwrap_or("none");

        match rail_str {
            "mesh_llm_passthrough" => {
                let endpoint = config
                    .get("executor_endpoint")
                    .and_then(Value::as_str)
                    .unwrap_or("http://localhost:8080");
                SettlementManager {
                    rail: SettlementRail::Lightning,
                    evm: None,
                    mesh_llm: Some(MeshLlmPassthrough::new(endpoint)),
                    managed_lightning: None,
                }
            }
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
                };
                SettlementManager {
                    rail: SettlementRail::Evm,
                    evm: Some(EvmSettlementAdapter::new(evm_config)),
                    mesh_llm: None,
                    managed_lightning: None,
                }
            }
            _ => {
                // "none" or unknown — internal UCR accounting only.
                SettlementManager {
                    rail: SettlementRail::None,
                    evm: None,
                    mesh_llm: None,
                    managed_lightning: None,
                }
            }
        }
    }

    /// Settle `amount_ucr` to `recipient` for `work_ref`.
    ///
    /// Priority: mesh_llm_passthrough (1) → managed_lightning (2) → evm (3) → none.
    pub fn settle(&self, amount_ucr: i64, recipient: &str, work_ref: &str) -> SettlementResult {
        // Priority 1: mesh-llm passthrough (immediate usability, zero build cost).
        if let Some(ref mesh) = self.mesh_llm {
            let amount_msat = amount_ucr.unsigned_abs() * 1_000;
            return mesh.settle_work_payment(amount_msat, work_ref);
        }

        // Priority 2: managed Lightning (Strike/Voltage).
        // `recipient` is treated as a BOLT-11 invoice when managed_lightning is active.
        if let Some(ref ml) = self.managed_lightning {
            let amount_msat = amount_ucr.unsigned_abs() * 1_000;
            return ml.pay_invoice_blocking(recipient, amount_msat);
        }

        // Priority 3: EVM/Polygon settlement.
        // raw_tx_hex is None here — callers with signing capability should call
        // EvmSettlementAdapter::submit_transfer directly with a pre-signed tx.
        if let Some(ref evm) = self.evm {
            return evm.submit_transfer(recipient, amount_ucr, None);
        }

        // None: internal accounting only — no on-chain settlement.
        SettlementResult {
            status: "internal_only".into(),
            tx_hash: None,
            error: Some("no settlement rail configured; amount recorded internally".into()),
            rail: SettlementRail::None,
        }
    }
}

impl SettlementManager {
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
        }
    }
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
        let manager = SettlementManager::from_config(&cfg(&[]));
        assert_eq!(manager.rail, SettlementRail::None);
        let result = manager.settle(1000, "peer-x", "work-1");
        assert_eq!(result.status, "internal_only");
        assert_eq!(result.rail, SettlementRail::None);
    }

    #[test]
    fn test_mesh_llm_passthrough_rail_configured() {
        let config = cfg(&[
            ("settlement_rail", json!("mesh_llm_passthrough")),
            ("executor_endpoint", json!("http://executor:8080")),
        ]);
        let manager = SettlementManager::from_config(&config);
        // Verify the rail is wired — actual HTTP is integration-tested against a live executor.
        assert!(manager.mesh_llm.is_some());
        assert_eq!(manager.rail, SettlementRail::Lightning);
        assert_eq!(
            manager.mesh_llm.as_ref().unwrap().executor_endpoint,
            "http://executor:8080"
        );
    }

    #[test]
    fn test_evm_rail_no_rpc() {
        let config = cfg(&[
            ("settlement_rail", json!("evm")),
            ("evm_token_settlement", json!(true)),
            // No evm_rpc_url — should return rpc_error.
        ]);
        let manager = SettlementManager::from_config(&config);
        assert!(manager.evm.is_some());
        let result = manager.settle(1000, "0x0000000000000000000000000000000000000001", "work-3");
        // Without rpc_url, EVM adapter returns rpc_error.
        assert_eq!(result.status, "rpc_error");
    }

    #[test]
    fn payment_settler_trait_dispatches() {
        let mut manager = SettlementManager::from_config(&cfg(&[]));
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
        let mut manager = SettlementManager::from_config(&cfg(&[]));
        let receipt = manager
            .settle_payment("m", "r", 20_000, [0u8; 32])
            .unwrap();
        assert_eq!(receipt.fee_ucr + receipt.mech_payment_ucr, 20_000);
        assert_eq!(manager.payment_type(), "none");
    }

    #[test]
    fn maybe_auto_settle_below_threshold_returns_none() {
        let manager = SettlementManager::from_config(&cfg(&[]));
        let config = SettlementConfig::default(); // threshold = 100
        let result = manager
            .maybe_auto_settle(50, &config, "peer-x", "work-1")
            .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn maybe_auto_settle_at_threshold_triggers_settlement() {
        let manager = SettlementManager::from_config(&cfg(&[]));
        let config = SettlementConfig::default(); // threshold = 100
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
        let manager = SettlementManager::from_config(&cfg(&[]));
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
}
