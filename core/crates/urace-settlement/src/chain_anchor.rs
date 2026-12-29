//! Chain anchor — publishes ledger seals and stake/asset events to an EVM contract.
//!
//! Ported from `chain_anchor.py` (Phase 1: enabled=false stub pattern).
//! Phase 1 (current): all publish calls are no-ops when `enabled = false`.
//! Phase 2+: live EVM calls via submit_live(); stub is intentional until alloy wiring.
//! §62z: any on-chain anchor that constitutes a spend must route through authority.

use hex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

// ---------------------------------------------------------------------------
// Error type
// ---------------------------------------------------------------------------

#[derive(Debug, Error)]
pub enum ChainAnchorError {
    #[error("chain anchor not enabled")]
    NotEnabled,
    #[error("contract address not configured: {0}")]
    NotConfigured(String),
    #[error("no wallet key available — cannot submit tx")]
    NoWallet,
    #[error("live EVM submission failed: {0}")]
    LiveNotImplemented(String),
    #[error("RPC error: {0}")]
    RpcError(String),
    #[error("network error: {0}")]
    NetworkError(String),
    #[error("serialization error: {0}")]
    Serialization(String),
}

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

/// Runtime configuration for chain_anchor (fields under `ledger.chain_anchor`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainAnchorConfig {
    /// Enable or disable all on-chain anchoring (Phase 2+: set true).
    pub enabled: bool,
    /// Target network identifier.
    pub network: String,
    /// JSON-RPC endpoint URL (Infura / Alchemy / public).
    pub rpc_url: Option<String>,
    /// Deployed HashRegistry contract address.
    pub hash_registry_address: Option<String>,
    /// Deployed StakeLedger contract address.
    pub stake_ledger_address: Option<String>,
    /// Deployed AssetRegistry contract address.
    pub asset_registry_address: Option<String>,
    /// Environment variable name holding the hex private key (never hardcode).
    pub wallet_key_env: String,
    /// Sender address (`0x` + 40 hex) for nonce seeding — must match the key in `wallet_key_env`.
    /// Required for live submission; nonce is seeded from `eth_getTransactionCount` on first use.
    pub wallet_address: Option<String>,
    /// Log tx but do not broadcast — safe default.
    pub dry_run: bool,
    /// Gas limit for contract calls.
    pub gas_limit: u64,
    /// Anchor every N seals (1 = every seal).
    pub publish_every_n_seals: u32,
    /// EIP-155 chain ID (default: 137 = Polygon Mainnet).
    #[serde(default = "default_chain_id")]
    pub chain_id: u64,
    /// Gas price in Gwei (default: 30 for Polygon).
    #[serde(default = "default_gas_price_gwei")]
    pub gas_price_gwei: u64,
}

fn default_chain_id() -> u64 {
    crate::evm::POLYGON_CHAIN_ID
}

fn default_gas_price_gwei() -> u64 {
    crate::evm::POLYGON_GAS_PRICE_GWEI
}

impl Default for ChainAnchorConfig {
    fn default() -> Self {
        ChainAnchorConfig {
            enabled: false,
            network: "polygon-amoy".into(),
            rpc_url: None,
            hash_registry_address: None,
            stake_ledger_address: None,
            asset_registry_address: None,
            wallet_key_env: "URACE_CHAIN_KEY".into(),
            wallet_address: None,
            dry_run: true,
            gas_limit: 60_000,
            publish_every_n_seals: 1,
            chain_id: crate::evm::POLYGON_CHAIN_ID,
            gas_price_gwei: crate::evm::POLYGON_GAS_PRICE_GWEI,
        }
    }
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// Payload for a ledger block seal anchor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealRow {
    pub block_hash: String,
    pub block_height: u64,
    pub rows_hash: String,
    pub at_unix: u64,
}

/// Stake event kinds mirroring the Python constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StakeKind {
    StakeMint,
    StakeSlash,
    StakeResolve,
}

impl StakeKind {
    #[allow(dead_code)] // used when live-call stubs are filled in
    fn as_u8(self) -> u8 {
        match self {
            StakeKind::StakeMint => 0,
            StakeKind::StakeSlash => 1,
            StakeKind::StakeResolve => 2,
        }
    }
}

/// Payload for a stake event anchor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StakeEvent {
    pub kind: StakeKind,
    pub feature_id: String,
    pub peer_id: String,
    pub amount_units: u64,
    pub at_unix: u64,
}

/// Payload for an asset earning anchor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetEarning {
    pub feature_id: String,
    pub owner_peer_id: String,
    pub earn_units: u64,
    pub cumulative_earn_units: u64,
    pub at_unix: u64,
}

/// Payload for an asset transfer anchor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetTransfer {
    pub feature_id: String,
    pub from_peer_id: String,
    pub to_peer_id: String,
    pub cumulative_earn_at_transfer: u64,
    pub at_unix: u64,
}

// ---------------------------------------------------------------------------
// Anchor receipt
// ---------------------------------------------------------------------------

/// Result of an anchor publish call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorReceipt {
    /// True when the call was recorded but not broadcast (dry_run=true).
    pub dry_run: bool,
    /// Transaction hash on success (hex string with 0x prefix).
    pub tx_hash: Option<String>,
    /// EVM status code (1 = success) on live call.
    pub status: Option<u8>,
    /// Echo of the block height (for seal receipts).
    pub block_height: Option<u64>,
    /// Echo of the feature_id (for asset/stake receipts).
    pub feature_id: Option<String>,
    /// Echo of the kind (for stake receipts).
    pub kind: Option<String>,
}

// ---------------------------------------------------------------------------
// Adapter
// ---------------------------------------------------------------------------

/// Thin adapter over the EVM contracts for chain anchoring.
pub struct ChainAnchorAdapter {
    config: ChainAnchorConfig,
    /// Tracks per-address nonce across live submissions.  Seeded from
    /// `eth_getTransactionCount` on first use, then incremented in-process.
    evm_nonces: crate::evm::EvmSettlementAdapter,
}

impl ChainAnchorAdapter {
    pub fn new(config: ChainAnchorConfig) -> Self {
        let evm_config = crate::evm::EvmConfig {
            rpc_url: config.rpc_url.clone(),
            chain_id: config.chain_id,
            contract_address: None,
            token_settlement: false,
            default_gas_price_gwei: config.gas_price_gwei,
            default_gas_limit: 300_000,
        };
        ChainAnchorAdapter {
            evm_nonces: crate::evm::EvmSettlementAdapter::new(evm_config),
            config,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(ChainAnchorConfig::default())
    }

    /// Return the next nonce for the configured wallet address, seeding from
    /// the chain on first use.  Falls back to 0 when `wallet_address` is not
    /// configured — callers must set `wallet_address` for live submission.
    fn next_nonce_for_wallet(&self) -> u64 {
        let addr = self
            .config
            .wallet_address
            .as_deref()
            .unwrap_or("0x0000000000000000000000000000000000000000");
        // Best-effort: seed nonce from chain on first call; log and continue on failure.
        if let Err(e) = self.evm_nonces.seed_nonce_from_chain(addr) {
            tracing::warn!(address = %addr, error = %e, "chain_anchor: failed to seed nonce; using cached value");
        }
        self.evm_nonces.next_nonce(addr)
    }

    /// Advance the in-process nonce after a successful submission.
    fn advance_wallet_nonce(&self) {
        let addr = self
            .config
            .wallet_address
            .as_deref()
            .unwrap_or("0x0000000000000000000000000000000000000000");
        self.evm_nonces.advance_nonce(addr);
    }

    /// Anchor a ledger block seal to the HashRegistry contract.
    pub fn publish_seal(&self, seal: &SealRow) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        if !self.config.enabled {
            return Ok(None);
        }
        let addr = self
            .config
            .hash_registry_address
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ChainAnchorError::NotConfigured("hash_registry_address".into()))?;

        if self.config.dry_run {
            tracing::info!(
                "chain_anchor [dry_run] would store seal height={} hash={:.8}... on {}",
                seal.block_height,
                seal.block_hash,
                self.config.network
            );
            return Ok(Some(AnchorReceipt {
                dry_run: true,
                tx_hash: None,
                status: None,
                block_height: Some(seal.block_height),
                feature_id: None,
                kind: None,
            }));
        }

        // §62z: caller must check authority before calling — this path submits a tx (spends gas).
        self.submit_live_seal(seal, addr)
    }

    /// Anchor a stake event (mint/slash/resolve) to the StakeLedger contract.
    pub fn publish_stake_event(
        &self,
        event: &StakeEvent,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        if !self.config.enabled {
            return Ok(None);
        }
        let addr = self
            .config
            .stake_ledger_address
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ChainAnchorError::NotConfigured("stake_ledger_address".into()))?;

        if self.config.dry_run {
            tracing::info!(
                "chain_anchor [dry_run] would record stake kind={:?} feature={:.12} on {}",
                event.kind,
                event.feature_id,
                self.config.network
            );
            return Ok(Some(AnchorReceipt {
                dry_run: true,
                tx_hash: None,
                status: None,
                block_height: None,
                feature_id: Some(event.feature_id.clone()),
                kind: Some(format!("{:?}", event.kind)),
            }));
        }

        // §62z: caller must check authority before calling — stake events constitute a financial record.
        self.submit_live_stake(event, addr)
    }

    /// Anchor an asset earning event to the AssetRegistry contract (Phase 3.5).
    pub fn publish_asset_earning(
        &self,
        earning: &AssetEarning,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        if !self.config.enabled {
            return Ok(None);
        }
        let addr = self
            .config
            .asset_registry_address
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ChainAnchorError::NotConfigured("asset_registry_address".into()))?;

        if self.config.dry_run {
            tracing::info!(
                "chain_anchor [dry_run] would record asset earn feature={:.12} +{} (cum={}) on {}",
                earning.feature_id,
                earning.earn_units,
                earning.cumulative_earn_units,
                self.config.network
            );
            return Ok(Some(AnchorReceipt {
                dry_run: true,
                tx_hash: None,
                status: None,
                block_height: None,
                feature_id: Some(earning.feature_id.clone()),
                kind: None,
            }));
        }

        // §62z: caller must check authority before calling — asset earning alters financial state.
        self.submit_live_asset_earning(earning, addr)
    }

    /// Anchor an asset transfer event to the AssetRegistry contract (Phase 3.5).
    pub fn publish_asset_transfer(
        &self,
        transfer: &AssetTransfer,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        if !self.config.enabled {
            return Ok(None);
        }
        let addr = self
            .config
            .asset_registry_address
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ChainAnchorError::NotConfigured("asset_registry_address".into()))?;

        if self.config.dry_run {
            tracing::info!(
                "chain_anchor [dry_run] would transfer asset feature={:.12} -> {:.12} on {}",
                transfer.feature_id,
                transfer.to_peer_id,
                self.config.network
            );
            return Ok(Some(AnchorReceipt {
                dry_run: true,
                tx_hash: None,
                status: None,
                block_height: None,
                feature_id: Some(transfer.feature_id.clone()),
                kind: None,
            }));
        }

        // §62z: caller must check authority before calling — asset transfer constitutes a spend/ownership change.
        self.submit_live_asset_transfer(transfer, addr)
    }

    /// Return anchor status for inclusion in `urace status` output.
    pub fn status(&self) -> AnchorStatus {
        if !self.config.enabled {
            return AnchorStatus {
                enabled: false,
                network: None,
                connected: false,
                latest_block: None,
                dry_run: self.config.dry_run,
                hash_registry: None,
                stake_ledger: None,
            };
        }
        // Probe connectivity via eth_blockNumber — fast, read-only, no signing required.
        let (connected, latest_block) = self
            .config
            .rpc_url
            .as_ref()
            .and_then(|url| probe_block_number(url).ok())
            .map(|b| (true, Some(b)))
            .unwrap_or((false, None));

        AnchorStatus {
            enabled: true,
            network: Some(self.config.network.clone()),
            connected,
            latest_block,
            dry_run: self.config.dry_run,
            hash_registry: self.config.hash_registry_address.clone(),
            stake_ledger: self.config.stake_ledger_address.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// RPC connectivity probe
// ---------------------------------------------------------------------------

/// Call `eth_blockNumber` on `rpc_url` and return the block number as `u64`.
/// Used by `status()` to report live connectivity without signing anything.
fn probe_block_number(rpc_url: &str) -> Result<u64, ChainAnchorError> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "eth_blockNumber",
        "params": [],
        "id": 1
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| ChainAnchorError::NetworkError(e.to_string()))?;
    let resp: serde_json::Value = client
        .post(rpc_url)
        .json(&body)
        .send()
        .map_err(|e| ChainAnchorError::NetworkError(e.to_string()))?
        .json()
        .map_err(|e| ChainAnchorError::NetworkError(e.to_string()))?;
    let hex_block = resp["result"].as_str().ok_or_else(|| {
        ChainAnchorError::NotConfigured("eth_blockNumber returned no result".into())
    })?;
    u64::from_str_radix(hex_block.trim_start_matches("0x"), 16)
        .map_err(|e| ChainAnchorError::NotConfigured(format!("block number parse: {e}")))
}

// ---------------------------------------------------------------------------
// Live-call implementation — manual ABI encoding + eth_sendRawTransaction
// ---------------------------------------------------------------------------

impl ChainAnchorAdapter {
    /// Send a raw pre-signed transaction hex to the configured RPC endpoint.
    ///
    /// Returns the tx hash on success.  The caller is responsible for signing
    /// (the private key is read from `wallet_key_env`).  When `dry_run` is
    /// true the callers return early before reaching here, so this path only
    /// executes for real live calls.
    fn send_raw_tx(&self, raw_tx_hex: &str) -> Result<String, ChainAnchorError> {
        let rpc_url = self
            .config
            .rpc_url
            .as_ref()
            .ok_or_else(|| ChainAnchorError::NotConfigured("rpc_url not set".into()))?;

        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_sendRawTransaction",
            "params": [raw_tx_hex],
            "id": 1
        });

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| ChainAnchorError::NetworkError(e.to_string()))?;

        let resp: serde_json::Value = client
            .post(rpc_url)
            .json(&body)
            .send()
            .map_err(|e| ChainAnchorError::NetworkError(e.to_string()))?
            .json()
            .map_err(|e| ChainAnchorError::NetworkError(format!("response parse: {e}")))?;

        if let Some(err) = resp.get("error") {
            return Err(ChainAnchorError::RpcError(err.to_string()));
        }

        resp.get("result")
            .and_then(|v| v.as_str())
            .map(|s| s.to_owned())
            .ok_or_else(|| ChainAnchorError::RpcError("no result in response".into()))
    }

    /// Build ABI-encoded calldata for a function selector + 32-byte-slot params.
    ///
    /// `selector_sig`: the function signature string used to compute keccak256 selector,
    /// e.g. `"recordSeal(bytes32,uint64)"`.
    /// `params`: each element is a value already encoded as a 32-byte slot (big-endian, zero-padded).
    fn build_calldata(selector_sig: &str, params: &[[u8; 32]]) -> Vec<u8> {
        // selector = SHA-256(selector_sig)[0..4] per task spec (not keccak, explicitly SHA-256)
        let hash = sha256_id(selector_sig);
        let mut data = Vec::with_capacity(4 + params.len() * 32);
        data.extend_from_slice(&hash[..4]);
        for slot in params {
            data.extend_from_slice(slot);
        }
        data
    }

    /// Encode a u64 as a 32-byte big-endian slot.
    fn u64_to_slot(v: u64) -> [u8; 32] {
        let mut slot = [0u8; 32];
        slot[24..].copy_from_slice(&v.to_be_bytes());
        slot
    }

    /// Encode a u8 as a 32-byte big-endian slot.
    fn u8_to_slot(v: u8) -> [u8; 32] {
        let mut slot = [0u8; 32];
        slot[31] = v;
        slot
    }

    /// Read the private key hex from the env var named in `wallet_key_env`.
    ///
    /// Never hardcodes or logs the key.  Returns `Err(NoWallet)` if not set.
    fn read_wallet_key(&self) -> Result<Vec<u8>, ChainAnchorError> {
        let key_hex =
            std::env::var(&self.config.wallet_key_env).map_err(|_| ChainAnchorError::NoWallet)?;
        let key_hex = key_hex.trim().trim_start_matches("0x");
        hex::decode(key_hex).map_err(|_| {
            ChainAnchorError::LiveNotImplemented("wallet key hex decode failed".into())
        })
    }

    /// Submit a seal to HashRegistry on-chain and wait for confirmation.
    ///
    /// ABI: `recordSeal(bytes32 blockHash, uint64 blockHeight)` — selector from SHA-256.
    /// Signs, submits via `eth_sendRawTransaction`, then polls for receipt (30 × 2 s).
    fn submit_live_seal(
        &self,
        seal: &SealRow,
        contract_addr: &str,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        let key_bytes = self.read_wallet_key()?;

        let block_hash_slot = hex_to_bytes32(&seal.block_hash);
        let height_slot = Self::u64_to_slot(seal.block_height);
        let calldata = Self::build_calldata(
            "recordSeal(bytes32,uint64)",
            &[block_hash_slot, height_slot],
        );

        let nonce = self.next_nonce_for_wallet();
        let raw_tx = crate::evm::build_signed_erc20_tx_raw(
            &key_bytes,
            contract_addr,
            &calldata,
            self.config.gas_limit,
            nonce,
            self.config.chain_id,
            self.config.gas_price_gwei,
        )
        .map_err(|e| ChainAnchorError::LiveNotImplemented(e.to_string()))?;

        let tx_hash = self.send_raw_tx(&raw_tx)?;
        self.advance_wallet_nonce();

        let status = self.poll_receipt_status(&tx_hash)?;
        tracing::info!(
            "chain_anchor seal anchored height={} tx={} status={}",
            seal.block_height,
            tx_hash,
            status
        );
        Ok(Some(AnchorReceipt {
            dry_run: false,
            tx_hash: Some(tx_hash),
            status: Some(status),
            block_height: Some(seal.block_height),
            feature_id: None,
            kind: None,
        }))
    }

    /// Submit a stake record to StakeLedger on-chain and wait for confirmation.
    ///
    /// ABI: `recordStake(bytes32 featureId, bytes32 peerId, uint64 amountUnits, uint8 kind)`.
    fn submit_live_stake(
        &self,
        event: &StakeEvent,
        contract_addr: &str,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        let key_bytes = self.read_wallet_key()?;

        let feature_slot = sha256_id(&event.feature_id);
        let peer_slot = sha256_id(&event.peer_id);
        let amount_slot = Self::u64_to_slot(event.amount_units);
        let kind_slot = Self::u8_to_slot(event.kind.as_u8());

        let calldata = Self::build_calldata(
            "recordStake(bytes32,bytes32,uint64,uint8)",
            &[feature_slot, peer_slot, amount_slot, kind_slot],
        );

        let nonce = self.next_nonce_for_wallet();
        let raw_tx = crate::evm::build_signed_erc20_tx_raw(
            &key_bytes,
            contract_addr,
            &calldata,
            self.config.gas_limit,
            nonce,
            self.config.chain_id,
            self.config.gas_price_gwei,
        )
        .map_err(|e| ChainAnchorError::LiveNotImplemented(e.to_string()))?;

        let tx_hash = self.send_raw_tx(&raw_tx)?;
        self.advance_wallet_nonce();
        let status = self.poll_receipt_status(&tx_hash)?;
        tracing::info!(
            "chain_anchor stake anchored feature={} kind={:?} tx={} status={}",
            event.feature_id,
            event.kind,
            tx_hash,
            status
        );
        Ok(Some(AnchorReceipt {
            dry_run: false,
            tx_hash: Some(tx_hash),
            status: Some(status),
            block_height: None,
            feature_id: Some(event.feature_id.clone()),
            kind: Some(format!("{:?}", event.kind)),
        }))
    }

    /// Submit an asset earning record to AssetRegistry on-chain.
    ///
    /// ABI: `recordEarning(bytes32 featureId, bytes32 ownerId, uint64 earnUnits, uint64 cumulativeUnits)`.
    fn submit_live_asset_earning(
        &self,
        earning: &AssetEarning,
        contract_addr: &str,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        let key_bytes = self.read_wallet_key()?;

        let feature_slot = sha256_id(&earning.feature_id);
        let owner_slot = sha256_id(&earning.owner_peer_id);
        let earn_slot = Self::u64_to_slot(earning.earn_units);
        let cumulative_slot = Self::u64_to_slot(earning.cumulative_earn_units);

        let calldata = Self::build_calldata(
            "recordEarning(bytes32,bytes32,uint64,uint64)",
            &[feature_slot, owner_slot, earn_slot, cumulative_slot],
        );

        let nonce = self.next_nonce_for_wallet();
        let raw_tx = crate::evm::build_signed_erc20_tx_raw(
            &key_bytes,
            contract_addr,
            &calldata,
            self.config.gas_limit,
            nonce,
            self.config.chain_id,
            self.config.gas_price_gwei,
        )
        .map_err(|e| ChainAnchorError::LiveNotImplemented(e.to_string()))?;

        let tx_hash = self.send_raw_tx(&raw_tx)?;
        self.advance_wallet_nonce();
        let status = self.poll_receipt_status(&tx_hash)?;
        tracing::info!(
            "chain_anchor asset earning anchored feature={} earn={} tx={} status={}",
            earning.feature_id,
            earning.earn_units,
            tx_hash,
            status
        );
        Ok(Some(AnchorReceipt {
            dry_run: false,
            tx_hash: Some(tx_hash),
            status: Some(status),
            block_height: None,
            feature_id: Some(earning.feature_id.clone()),
            kind: None,
        }))
    }

    /// Submit an asset transfer record to AssetRegistry on-chain.
    ///
    /// ABI: `recordTransfer(bytes32 featureId, bytes32 fromId, bytes32 toId, uint64 cumulativeEarn)`.
    fn submit_live_asset_transfer(
        &self,
        transfer: &AssetTransfer,
        contract_addr: &str,
    ) -> Result<Option<AnchorReceipt>, ChainAnchorError> {
        let key_bytes = self.read_wallet_key()?;

        let feature_slot = sha256_id(&transfer.feature_id);
        let from_slot = sha256_id(&transfer.from_peer_id);
        let to_slot = sha256_id(&transfer.to_peer_id);
        let cumulative_slot = Self::u64_to_slot(transfer.cumulative_earn_at_transfer);

        let calldata = Self::build_calldata(
            "recordTransfer(bytes32,bytes32,bytes32,uint64)",
            &[feature_slot, from_slot, to_slot, cumulative_slot],
        );

        let nonce = self.next_nonce_for_wallet();
        let raw_tx = crate::evm::build_signed_erc20_tx_raw(
            &key_bytes,
            contract_addr,
            &calldata,
            self.config.gas_limit,
            nonce,
            self.config.chain_id,
            self.config.gas_price_gwei,
        )
        .map_err(|e| ChainAnchorError::LiveNotImplemented(e.to_string()))?;

        let tx_hash = self.send_raw_tx(&raw_tx)?;
        self.advance_wallet_nonce();
        let status = self.poll_receipt_status(&tx_hash)?;
        tracing::info!(
            "chain_anchor asset transfer anchored feature={} -> {} tx={} status={}",
            transfer.from_peer_id,
            transfer.to_peer_id,
            tx_hash,
            status
        );
        Ok(Some(AnchorReceipt {
            dry_run: false,
            tx_hash: Some(tx_hash),
            status: Some(status),
            block_height: None,
            feature_id: Some(transfer.feature_id.clone()),
            kind: None,
        }))
    }

    /// Poll for on-chain confirmation of `tx_hash` and return the EVM status code.
    ///
    /// Calls `EvmSettlementAdapter::poll_receipt_with_retry` (30 attempts × 2 s).
    /// Returns the `status` field from the receipt (1 = success, 0 = reverted).
    fn poll_receipt_status(&self, tx_hash: &str) -> Result<u8, ChainAnchorError> {
        let rpc_url = self
            .config
            .rpc_url
            .as_ref()
            .ok_or_else(|| ChainAnchorError::NotConfigured("rpc_url not set".into()))?;
        let receipt =
            crate::evm::EvmSettlementAdapter::poll_receipt_with_retry(rpc_url, tx_hash, 30, 2_000)
                .map_err(|e| ChainAnchorError::RpcError(e.to_string()))?;
        let status = receipt
            .get("status")
            .and_then(|v| v.as_str())
            .and_then(|s| u8::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0);
        Ok(status)
    }
}

// ---------------------------------------------------------------------------
// Status record
// ---------------------------------------------------------------------------

/// Snapshot of current anchor connectivity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorStatus {
    pub enabled: bool,
    pub network: Option<String>,
    pub connected: bool,
    pub latest_block: Option<u64>,
    pub dry_run: bool,
    pub hash_registry: Option<String>,
    pub stake_ledger: Option<String>,
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Compute SHA-256 of a UTF-8 string, returning a 32-byte array.
pub fn sha256_id(s: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    h.finalize().into()
}

/// Decode a hex string (with or without 0x prefix) into a 32-byte array.
/// Pads / truncates to 32 bytes, matching the Python `ljust(64,'0')[:64]` logic.
pub fn hex_to_bytes32(hex: &str) -> [u8; 32] {
    let stripped = hex.strip_prefix("0x").unwrap_or(hex);
    let padded = format!("{:0<64}", stripped);
    let truncated = &padded[..padded.len().min(64)];
    let mut out = [0u8; 32];
    for (i, item) in out.iter_mut().enumerate() {
        let byte_str = truncated.get(i * 2..i * 2 + 2).unwrap_or("00");
        *item = u8::from_str_radix(byte_str, 16).unwrap_or(0);
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn disabled_adapter() -> ChainAnchorAdapter {
        ChainAnchorAdapter::with_defaults()
    }

    fn dry_run_adapter() -> ChainAnchorAdapter {
        ChainAnchorAdapter::new(ChainAnchorConfig {
            enabled: true,
            dry_run: true,
            hash_registry_address: Some("0xDeAdBeEfDeAdBeEfDeAdBeEfDeAdBeEf00000001".into()),
            stake_ledger_address: Some("0xDeAdBeEfDeAdBeEfDeAdBeEfDeAdBeEf00000002".into()),
            asset_registry_address: Some("0xDeAdBeEfDeAdBeEfDeAdBeEfDeAdBeEf00000003".into()),
            ..ChainAnchorConfig::default()
        })
    }

    #[test]
    fn disabled_publish_seal_returns_none() {
        let seal = SealRow {
            block_hash: "abc123".into(),
            block_height: 42,
            rows_hash: "def456".into(),
            at_unix: 0,
        };
        let result = disabled_adapter().publish_seal(&seal).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn dry_run_seal_returns_receipt_without_tx() {
        let seal = SealRow {
            block_hash: "deadbeef".into(),
            block_height: 7,
            rows_hash: "cafebabe".into(),
            at_unix: 100,
        };
        let receipt = dry_run_adapter()
            .publish_seal(&seal)
            .unwrap()
            .expect("expected receipt");
        assert!(receipt.dry_run);
        assert_eq!(receipt.block_height, Some(7));
        assert!(receipt.tx_hash.is_none());
    }

    #[test]
    fn dry_run_stake_event_returns_receipt() {
        let event = StakeEvent {
            kind: StakeKind::StakeMint,
            feature_id: "feat-001".into(),
            peer_id: "peer-abc".into(),
            amount_units: 500,
            at_unix: 200,
        };
        let receipt = dry_run_adapter()
            .publish_stake_event(&event)
            .unwrap()
            .expect("expected receipt");
        assert!(receipt.dry_run);
        assert_eq!(receipt.feature_id.as_deref(), Some("feat-001"));
    }

    #[test]
    fn hex_to_bytes32_pads_short_hex() {
        let b = hex_to_bytes32("ff");
        assert_eq!(b[0], 0xff);
        assert_eq!(b[1], 0x00);
    }

    #[test]
    fn live_call_without_wallet_key_returns_no_wallet_error() {
        // Ensure the wallet env var is not set so live submission fails at key-read stage.
        std::env::remove_var("URACE_CHAIN_KEY");
        let adapter = ChainAnchorAdapter::new(ChainAnchorConfig {
            enabled: true,
            dry_run: false,
            hash_registry_address: Some("0xDeAdBeEfDeAdBeEfDeAdBeEfDeAdBeEf00000001".into()),
            ..ChainAnchorConfig::default()
        });
        let seal = SealRow {
            block_hash: "aa".into(),
            block_height: 1,
            rows_hash: "bb".into(),
            at_unix: 0,
        };
        let err = adapter.publish_seal(&seal).unwrap_err();
        assert!(matches!(err, ChainAnchorError::NoWallet));
    }
}
