//! AlloyEvmAdapter — alloy-rs backed EVM settlement rail.
//!
//! Enabled only when the `evm-alloy` feature is active.
//! Replaces hand-rolled nonce tracking, gas estimation, and receipt polling
//! with alloy's `ProviderBuilder` + `PrivateKeySigner` pipeline.
//!
//! The existing `EvmSettlementAdapter` (in `evm.rs`) remains the default
//! when this feature is not enabled.

#![cfg(feature = "evm-alloy")]

use alloy::{
    network::EthereumWallet,
    primitives::{Address, U256},
    providers::ProviderBuilder,
    signers::local::PrivateKeySigner,
    sol,
};
use std::str::FromStr;

use crate::{
    rail_adapters::{RailAdapter, RailError, SubmitReceipt},
    SettlementError,
    instruction::{InstructionStatus, SettlementInstruction, SettlementRail},
};

// ── Minimal ERC-20 ABI (transfer only) ───────────────────────────────────────

sol! {
    #[allow(missing_docs)]
    #[sol(rpc)]
    interface IERC20 {
        function transfer(address to, uint256 value) external returns (bool);
    }
}

// ── TxHash newtype ────────────────────────────────────────────────────────────

/// Opaque transaction hash returned from `transfer_erc20`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxHash(pub String);

impl std::fmt::Display for TxHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

// ── AlloyEvmAdapter ───────────────────────────────────────────────────────────

/// EVM settlement adapter backed by alloy-rs.
///
/// Accepts an HTTP RPC URL and a hex private key; uses alloy's
/// `ProviderBuilder` for transport and `PrivateKeySigner` for signing.
/// Nonce management, gas estimation, and receipt waiting are all handled
/// by alloy — no hand-rolled RLP or JSON-RPC plumbing.
pub struct AlloyEvmAdapter {
    rpc_url: String,
    private_key_hex: String,
}

impl AlloyEvmAdapter {
    /// Construct the adapter.
    ///
    /// `rpc_url` — HTTP(S) JSON-RPC endpoint (e.g. `"https://polygon-rpc.com"`).
    /// `private_key_hex` — 32-byte secp256k1 key as hex (with or without `0x` prefix).
    pub fn new(rpc_url: impl Into<String>, private_key_hex: impl Into<String>) -> Self {
        AlloyEvmAdapter {
            rpc_url: rpc_url.into(),
            private_key_hex: private_key_hex.into(),
        }
    }

    /// Submit an ERC-20 transfer to `token_addr`, sending `amount_units` to `to_addr`.
    ///
    /// Returns the transaction hash on success.
    /// Nonce, gas estimation, and receipt wait are handled by alloy.
    ///
    /// This is an `async` method; call it from a tokio runtime.
    pub async fn transfer_erc20(
        &self,
        token_addr: &str,
        to_addr: &str,
        amount_units: u128,
    ) -> Result<TxHash, SettlementError> {
        let signer = PrivateKeySigner::from_str(
            self.private_key_hex.trim_start_matches("0x"),
        )
        .map_err(|e| SettlementError::Rpc(format!("invalid private key: {e}")))?;

        let wallet = EthereumWallet::from(signer);

        let provider = ProviderBuilder::new()
            .wallet(wallet)
            .connect_http(
                self.rpc_url
                    .parse()
                    .map_err(|e| SettlementError::Rpc(format!("invalid RPC URL: {e}")))?,
            );

        let token = Address::from_str(token_addr)
            .map_err(|e| SettlementError::Rpc(format!("invalid token address: {e}")))?;
        let to = Address::from_str(to_addr)
            .map_err(|e| SettlementError::Rpc(format!("invalid recipient address: {e}")))?;

        let contract = IERC20::new(token, &provider);
        let amount = U256::from(amount_units);

        let pending = contract
            .transfer(to, amount)
            .send()
            .await
            .map_err(|e| SettlementError::RpcError(format!("transfer send: {e}")))?;

        let receipt = pending
            .get_receipt()
            .await
            .map_err(|e| SettlementError::RpcError(format!("receipt wait: {e}")))?;

        Ok(TxHash(format!("{:#x}", receipt.transaction_hash)))
    }
}

// ── RailAdapter impl ──────────────────────────────────────────────────────────

impl RailAdapter for AlloyEvmAdapter {
    fn submit(&self, instruction: &SettlementInstruction) -> Result<SubmitReceipt, RailError> {
        if instruction.status != InstructionStatus::Pending {
            return Err(RailError::InvalidStatus);
        }
        if instruction.rail != SettlementRail::Evm {
            return Err(RailError::WrongRail {
                expected: "Evm",
                got: format!("{:?}", instruction.rail),
            });
        }

        // The contract address comes from the instruction destination.
        // For ERC-20 settlement the destination encodes "token_addr|to_addr".
        // If the destination is a plain EVM address we treat it as the recipient
        // and require the token contract to be in URACE_EVM_CONTRACT_ADDR.
        let token_addr = std::env::var("URACE_EVM_CONTRACT_ADDR").unwrap_or_default();
        let to_addr = instruction.destination.clone();

        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            RailError::WrongRail {
                expected: "async runtime",
                got: "no tokio runtime found".to_owned(),
            }
        })?;

        let tx_hash = handle
            .block_on(self.transfer_erc20(&token_addr, &to_addr, instruction.amount_units as u128))
            .map_err(|e| RailError::WrongRail {
                expected: "ok",
                got: e.to_string(),
            })?;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let amount_wei = instruction.amount_units.saturating_mul(instruction.peg_rate_snapshot);
        let proof = crate::payment_proof::PaymentProof::Evm {
            tx_hash: tx_hash.0.clone(),
            block_num: 0,
            amount_wei,
        };
        Ok(SubmitReceipt {
            receipt_id: format!("alloy-evm-{}", &instruction.instruction_id[..8]),
            external_ref: tx_hash.0,
            confirmed_at_ms: now,
            payment_proof: Some(proof),
        })
    }
}

// ── UraceColdReserve ABI bindings ─────────────────────────────────────────────

sol! {
    #[allow(missing_docs)]
    #[sol(rpc)]
    interface IUraceColdReserve {
        function deposit(uint256 amount) external;
        function scheduleReleaseToHot(uint256 amount, uint256 activationTimestamp) external;
        function executeScheduledRelease(uint256 scheduleId) external;
        function cancelScheduledRelease(uint256 scheduleId) external;
        function emergencyTopUpHot(uint256 amount) external;
        function pause() external;
        function unpause() external;
        function balance() external view returns (uint256);
        function outstandingUcrEquivalent() external view returns (uint256);
        function isPaused() external view returns (bool);
        function hotMultisig() external view returns (address);
        function usdcToken() external view returns (address);
        function minTimelock() external view returns (uint256);
    }
}

/// Thin Rust wrapper around the `IUraceColdReserve` alloy bindings.
pub struct ColdReserveClient {
    address: Address,
    rpc_url: String,
    private_key_hex: String,
}

impl ColdReserveClient {
    pub fn new(address: &str, rpc_url: impl Into<String>, private_key_hex: impl Into<String>) -> Result<Self, SettlementError> {
        let _addr = Address::from_str(address)
            .map_err(|e| SettlementError::Rpc(format!("invalid address: {e}")))?;
        Ok(Self {
            address: _addr,
            rpc_url: rpc_url.into(),
            private_key_hex: private_key_hex.into(),
        })
    }

    pub fn contract_address(&self) -> Address { self.address }
    pub fn rpc_url(&self) -> &str { &self.rpc_url }

    /// Query the USDC balance held by the cold reserve contract.
    pub async fn query_balance(&self) -> Result<U256, SettlementError> {
        let provider = ProviderBuilder::new()
            .connect_http(
                self.rpc_url
                    .parse()
                    .map_err(|e| SettlementError::Rpc(format!("invalid RPC URL: {e}")))?,
            );
        let contract = IUraceColdReserve::new(self.address, &provider);
        contract
            .balance()
            .call()
            .await
            .map_err(|e| SettlementError::Rpc(format!("balance query failed: {e}")))
    }

    /// Query the USDC balance as a u128 (micro-USDC units). Caps at `u128::MAX`
    /// on the astronomically-unlikely path of a U256 overflow.
    pub async fn query_balance_u128(&self) -> Result<u128, SettlementError> {
        let raw = self.query_balance().await?;
        Ok(u128::try_from(raw).unwrap_or(u128::MAX))
    }

    /// Query whether the contract is paused.
    pub async fn query_is_paused(&self) -> Result<bool, SettlementError> {
        let provider = ProviderBuilder::new()
            .connect_http(
                self.rpc_url
                    .parse()
                    .map_err(|e| SettlementError::Rpc(format!("invalid RPC URL: {e}")))?,
            );
        let contract = IUraceColdReserve::new(self.address, &provider);
        contract
            .isPaused()
            .call()
            .await
            .map_err(|e| SettlementError::Rpc(format!("isPaused query failed: {e}")))
    }
}

// ── ColdOnlyReserveOracle ────────────────────────────────────────────────────

/// Live reserve oracle backed by `ColdReserveClient`. Reports the cold balance;
/// the hot half returns zero until the hot multisig adapter lands (PR-L6).
pub struct ColdOnlyReserveOracle {
    pub cold: ColdReserveClient,
}

impl ColdOnlyReserveOracle {
    pub fn new(cold: ColdReserveClient) -> Self {
        Self { cold }
    }
}

impl urace_economics::ReserveOracle for ColdOnlyReserveOracle {
    fn query_reserves(&self) -> Result<(u128, u128), urace_economics::ReserveOracleError> {
        // block_on from inside a tokio runtime is not supported — require one.
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| urace_economics::ReserveOracleError::Rpc("no tokio runtime".into()))?;
        let cold = handle
            .block_on(self.cold.query_balance_u128())
            .map_err(|e| urace_economics::ReserveOracleError::Rpc(e.to_string()))?;
        Ok((cold, 0))
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_alloy_adapter_builds() {
        let adapter = AlloyEvmAdapter::new(
            "https://polygon-rpc.com",
            "0x0101010101010101010101010101010101010101010101010101010101010101",
        );
        assert_eq!(adapter.rpc_url, "https://polygon-rpc.com");
        assert!(adapter.private_key_hex.starts_with("0x"));
    }

    #[test]
    fn test_alloy_adapter_wrong_rail_errors() {
        use crate::instruction::{SettlementInstructionBuilder, SettlementRail as InstrRail};
        use urace_economics::{EconomicEntitlement, EntitlementFundingSource, EntitlementReason};

        let adapter = AlloyEvmAdapter::new("https://polygon-rpc.com", "0x01".repeat(32));
        let ent = EconomicEntitlement {
            entitlement_id: "ent-alloy-01".to_owned(),
            account_id: "alice".to_owned(),
            amount_units: 100,
            reason: EntitlementReason::GovernanceReward,
            epoch: 0,
            authority_ref: "auth".to_owned(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };
        let funding = EntitlementFundingSource::new("pool-1", "pool-acct", 10_000);
        let instr = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "lnbc1...",
            InstrRail::Lightning,
        );
        let err = adapter.submit(&instr).unwrap_err();
        assert!(matches!(err, RailError::WrongRail { .. }));
    }

    #[test]
    fn test_alloy_adapter_invalid_status_errors() {
        use crate::instruction::{
            InstructionStatus, SettlementInstructionBuilder, SettlementRail as InstrRail,
        };
        use urace_economics::{EconomicEntitlement, EntitlementFundingSource, EntitlementReason};

        let adapter = AlloyEvmAdapter::new("https://polygon-rpc.com", "0x01".repeat(32));
        let ent = EconomicEntitlement {
            entitlement_id: "ent-alloy-02".to_owned(),
            account_id: "bob".to_owned(),
            amount_units: 50,
            reason: EntitlementReason::GovernanceReward,
            epoch: 0,
            authority_ref: "auth".to_owned(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        };
        let funding = EntitlementFundingSource::new("pool-1", "pool-acct", 10_000);
        let mut instr = SettlementInstructionBuilder::build(
            &ent,
            &funding,
            "0xdAC17F958D2ee523a2206206994597C13D831ec7",
            InstrRail::Evm,
        );
        instr.status = InstructionStatus::Confirmed;
        let err = adapter.submit(&instr).unwrap_err();
        assert!(matches!(err, RailError::InvalidStatus));
    }

    #[test]
    fn cold_reserve_client_builds() {
        let client = ColdReserveClient::new(
            "0x1234567890123456789012345678901234567890",
            "https://base-rpc.publicnode.com",
            "0x0101010101010101010101010101010101010101010101010101010101010101",
        );
        assert!(client.is_ok());
        let c = client.unwrap();
        assert_eq!(c.rpc_url(), "https://base-rpc.publicnode.com");
    }
}
