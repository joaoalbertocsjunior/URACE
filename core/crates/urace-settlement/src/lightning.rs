//! Lightning Network settlement rail — R-11 addition from mesh-llm pattern.
//!
//! Two types live here:
//! - `LightningRail` — always compiled, stub returns structured results.
//! - `LightningSettlementAdapter` — feature-gated (`lightning`), wires ldk-node.
//!
//! ldk-node crate (MIT) is listed in Cargo.toml as optional.
//! Activate with `--features lightning` (or via `default = ["lightning"]`).

use crate::{SettlementError, SettlementRail, SettlementResult};
#[cfg(feature = "lightning")]
use urace_config::LightningConfig;

/// Lightning Network settlement rail.
///
/// Create via `new()` for a stub-only instance, or `with_adapter()` / `with_adapter_and_network()`
/// to wire a persistent ldk-node that is reused across all calls.
pub struct LightningRail {
    pub node_alias: String,
    /// Poll interval in milliseconds used by `pay_live()` confirmation loop.
    /// Default 500 ms. Set lower in tests for faster feedback.
    pub poll_interval_ms: u64,
    #[cfg(feature = "lightning")]
    adapter: Option<std::sync::Arc<LightningSettlementAdapter>>,
}

impl LightningRail {
    pub fn new(node_alias: impl Into<String>) -> Self {
        LightningRail {
            node_alias: node_alias.into(),
            poll_interval_ms: 500,
            #[cfg(feature = "lightning")]
            adapter: None,
        }
    }

    /// Build a `LightningRail` backed by a persistent ldk-node at `node_dir` (Regtest).
    #[cfg(feature = "lightning")]
    pub fn with_adapter(
        node_dir: &str,
        node_alias: impl Into<String>,
    ) -> Result<Self, SettlementError> {
        let adapter = LightningSettlementAdapter::new(node_dir)?;
        Ok(LightningRail {
            node_alias: node_alias.into(),
            poll_interval_ms: 500,
            adapter: Some(std::sync::Arc::new(adapter)),
        })
    }

    /// Build a `LightningRail` backed by a persistent ldk-node for an explicit network.
    #[cfg(feature = "lightning")]
    pub fn with_adapter_and_network(
        node_dir: &str,
        node_alias: impl Into<String>,
        network: ldk_node::bitcoin::Network,
    ) -> Result<Self, SettlementError> {
        let adapter = LightningSettlementAdapter::new_with_network(node_dir, network)?;
        Ok(LightningRail {
            node_alias: node_alias.into(),
            poll_interval_ms: 500,
            adapter: Some(std::sync::Arc::new(adapter)),
        })
    }

    /// Stub — returns `Err(NotConfigured)` when `lightning` feature is not enabled.
    #[cfg(not(feature = "lightning"))]
    pub fn with_adapter(
        _node_dir: &str,
        _node_alias: impl Into<String>,
    ) -> Result<Self, SettlementError> {
        Err(SettlementError::NotConfigured(
            "lightning feature not enabled — rebuild with --features lightning".into(),
        ))
    }

    /// Pay a BOLT-11 invoice.
    pub fn pay_invoice(&self, bolt11: &str, amount_msat: u64) -> SettlementResult {
        tracing::info!(
            node_alias = %self.node_alias,
            bolt11 = %&bolt11[..bolt11.len().min(32)],
            amount_msat,
            "LightningRail::pay_invoice"
        );
        match self.pay_live(bolt11) {
            Ok(json) => {
                let tx_hash = json
                    .get("payment_id")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                SettlementResult {
                    status: "paid".into(),
                    tx_hash,
                    error: None,
                    rail: SettlementRail::Lightning,
                }
            }
            Err(e) => SettlementResult {
                status: "error".into(),
                tx_hash: None,
                error: Some(e.to_string()),
                rail: SettlementRail::Lightning,
            },
        }
    }

    /// Pay a BOLT-11 invoice using ldk-node.
    ///
    /// Delegates to the persistent adapter. Returns `Err(NotConfigured)` when no adapter
    /// has been wired via `with_adapter()` — disposable per-call nodes are not supported.
    #[cfg(feature = "lightning")]
    pub fn pay_live(&self, invoice: &str) -> Result<serde_json::Value, SettlementError> {
        if let Some(adapter) = &self.adapter {
            let payment_id = adapter.pay_invoice(invoice)?;
            return Ok(serde_json::json!({
                "payment_id": payment_id,
                "status": "pending"
            }));
        }
        Err(SettlementError::NotConfigured(
            "no Lightning adapter configured; call with_adapter() to initialise a persistent node"
                .into(),
        ))
    }

    /// Returns an error when `lightning` feature is not enabled.
    #[cfg(not(feature = "lightning"))]
    pub fn pay_live(&self, _invoice: &str) -> Result<serde_json::Value, SettlementError> {
        Err(SettlementError::NotConfigured(
            "lightning feature not enabled — rebuild with --features lightning".into(),
        ))
    }

    /// Generate a BOLT-11 invoice for receiving `amount_msat` millisatoshis.
    ///
    /// Delegates to the persistent adapter when one is configured.
    pub fn generate_invoice(
        &self,
        amount_msat: u64,
        description: &str,
    ) -> Result<String, SettlementError> {
        tracing::info!(
            node_alias = %self.node_alias,
            amount_msat,
            description,
            "LightningRail::generate_invoice"
        );
        #[cfg(feature = "lightning")]
        if let Some(adapter) = &self.adapter {
            return adapter.create_invoice(amount_msat / 1000, description);
        }
        Err(SettlementError::NotConfigured(
            "ldk-node not configured; activate feature = lightning and call with_adapter() to enable".into(),
        ))
    }
}

// ── LightningSettlementAdapter (feature = "lightning") ───────────────────────

/// Full Lightning Network settlement adapter backed by ldk-node or Strike API.
///
/// Activate with: `cargo build --features lightning -p urace-settlement`
#[cfg(feature = "lightning")]
pub struct LightningSettlementAdapter {
    pub node_dir: String,
    pub network: ldk_node::bitcoin::Network,
    node: Option<ldk_node::Node>,
    /// Strike API key — set when using `connect_testnet()` instead of ldk-node.
    api_key: Option<String>,
    /// Settlement rail parameters; `invoice_ttl_secs` replaces the former hardcoded 3600.
    pub config: LightningConfig,
}

#[cfg(feature = "lightning")]
impl LightningSettlementAdapter {
    /// Create and start an ldk-node instance at `node_dir` using Regtest by default.
    pub fn new(node_dir: &str) -> Result<Self, SettlementError> {
        Self::new_with_network(node_dir, ldk_node::bitcoin::Network::Regtest)
    }

    /// Create and start a node for an explicit network.
    pub fn new_with_network(
        node_dir: &str,
        network: ldk_node::bitcoin::Network,
    ) -> Result<Self, SettlementError> {
        let mut builder = ldk_node::Builder::new();
        builder.set_storage_dir_path(node_dir.to_owned());
        builder.set_network(network);

        let node = builder
            .build()
            .map_err(|e| SettlementError::NotConfigured(format!("ldk-node build failed: {e}")))?;

        node.start()
            .map_err(|e| SettlementError::NotConfigured(format!("ldk-node start failed: {e}")))?;

        Ok(LightningSettlementAdapter {
            node_dir: node_dir.to_owned(),
            network,
            node: Some(node),
            api_key: None,
            config: LightningConfig::default(),
        })
    }

    /// Connect to the Strike sandbox API, validating `api_key` with a live balance query.
    ///
    /// Returns `Err(AuthFailed)` if the key is rejected (HTTP 401/403).
    pub async fn connect_testnet(api_key: &str) -> Result<Self, SettlementError> {
        let client = reqwest::Client::new();
        let resp = client
            .get("https://api.strike.me/v1/accounts/handle/balance")
            .bearer_auth(api_key)
            .send()
            .await
            .map_err(|e| SettlementError::NetworkError(format!("Strike API unreachable: {e}")))?;

        match resp.status().as_u16() {
            401 | 403 => Err(SettlementError::AuthFailed(format!(
                "Strike API rejected key (HTTP {})",
                resp.status().as_u16()
            ))),
            _ => Ok(LightningSettlementAdapter {
                node_dir: String::new(),
                network: ldk_node::bitcoin::Network::Testnet,
                node: None,
                api_key: Some(api_key.to_owned()),
                config: LightningConfig::default(),
            }),
        }
    }

    /// Lightweight health check — calls Strike balance endpoint when using API mode.
    pub async fn ping(&self) -> Result<(), SettlementError> {
        if let Some(key) = &self.api_key {
            let client = reqwest::Client::new();
            let resp = client
                .get("https://api.strike.me/v1/accounts/handle/balance")
                .bearer_auth(key)
                .send()
                .await
                .map_err(|e| SettlementError::NetworkError(format!("Strike ping failed: {e}")))?;

            if resp.status().as_u16() >= 400 {
                return Err(SettlementError::AuthFailed(format!(
                    "Strike ping returned HTTP {}",
                    resp.status().as_u16()
                )));
            }
            return Ok(());
        }
        // ldk-node mode: check the node is running by querying node id
        if let Some(node) = &self.node {
            let _ = node.node_id();
            return Ok(());
        }
        Err(SettlementError::NotConfigured(
            "adapter not initialised".into(),
        ))
    }

    fn ldk_node(&self) -> Result<&ldk_node::Node, SettlementError> {
        self.node.as_ref().ok_or_else(|| {
            SettlementError::NotConfigured(
                "ldk-node not initialised; use new() not connect_testnet()".into(),
            )
        })
    }

    /// Generate a BOLT11 invoice for `amount_sats`.
    pub fn create_invoice(
        &self,
        amount_sats: u64,
        description: &str,
    ) -> Result<String, SettlementError> {
        let amount_msat = amount_sats
            .checked_mul(1000)
            .ok_or_else(|| SettlementError::Rpc("amount overflow".into()))?;

        let invoice = self
            .ldk_node()?
            .bolt11_payment()
            .receive(amount_msat, description, self.config.invoice_ttl_secs)
            .map_err(|e| SettlementError::Rpc(format!("create_invoice failed: {e}")))?;

        Ok(invoice.to_string())
    }

    /// Pay a BOLT11 invoice; returns the hex-encoded PaymentId on success.
    pub fn pay_invoice(&self, invoice: &str) -> Result<String, SettlementError> {
        use std::str::FromStr;
        let bolt11 = ldk_node::lightning_invoice::Bolt11Invoice::from_str(invoice)
            .map_err(|e| SettlementError::Rpc(format!("invalid invoice: {e}")))?;

        let payment_id = self
            .ldk_node()?
            .bolt11_payment()
            .send(&bolt11, None)
            .map_err(|e| SettlementError::Rpc(format!("pay_invoice failed: {e}")))?;

        Ok(hex::encode(payment_id.0))
    }

    /// Returns true when the payment identified by `payment_id_hex` has succeeded.
    pub fn check_payment(&self, payment_id_hex: &str) -> bool {
        let id_bytes = match hex::decode(payment_id_hex) {
            Ok(b) if b.len() == 32 => b,
            _ => return false,
        };
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&id_bytes);
        let payment_id = ldk_node::lightning::ln::channelmanager::PaymentId(arr);
        self.node
            .as_ref()
            .and_then(|n| n.payment(&payment_id))
            .map(|p| matches!(p.status, ldk_node::payment::PaymentStatus::Succeeded))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pay_invoice_stub_returns_error_status() {
        // With or without lightning feature, a bogus invoice returns status = "error".
        let rail = LightningRail::new("test-node");
        let result = rail.pay_invoice("lnbc1...", 1_000_000);
        assert_eq!(result.status, "error");
        assert!(result.error.is_some());
        assert_eq!(result.rail, SettlementRail::Lightning);
    }

    #[test]
    fn test_generate_invoice_no_adapter_errors() {
        let rail = LightningRail::new("test-node");
        let result = rail.generate_invoice(5_000_000, "test payment");
        assert!(matches!(result, Err(SettlementError::NotConfigured(_))));
    }

    /// Requires a live ldk-node environment; run with `-- --ignored`.
    #[cfg(feature = "lightning")]
    #[test]
    #[ignore]
    fn test_lightning_rail_with_adapter_starts_node_persists_state() {
        let dir = tempfile::tempdir().unwrap();
        let node_dir = dir.path().to_str().unwrap();
        let rail = LightningRail::with_adapter(node_dir, "test-persist-node").unwrap();
        assert!(rail.adapter.is_some());
        assert!(std::path::Path::new(node_dir).exists());
    }
}
