//! Safe-compatible hot multisig adapter — balance query + encode-only tx proposal.
//!
//! This adapter NEVER submits transactions on-chain. It only:
//! 1. Reads the hot multisig's USDC balance via EVM RPC (`balanceOf`).
//! 2. ABI-encodes an unsigned `transfer(cold_reserve, amount)` calldata for
//!    signers to co-sign offline (e.g. via Safe UI).
//! 3. Computes a deterministic placeholder Safe tx hash for offline signing.
//!    The real EIP-712 Safe tx hash lands with PR-L5 when `alloy::signer-local`
//!    is wired through CLI signer onboarding.
//!
//! Enabled only when the `evm-alloy` feature is active.

#![cfg(feature = "evm-alloy")]

use alloy::{
    primitives::{Address, U256},
    providers::ProviderBuilder,
    sol,
    sol_types::SolCall,
};
use std::str::FromStr;

// Minimal ERC-20 ABI for balanceOf + transfer.
sol! {
    #[allow(missing_docs)]
    #[sol(rpc)]
    interface IERC20 {
        function balanceOf(address who) external view returns (uint256);
        function transfer(address to, uint256 amount) external returns (bool);
    }
}

// Minimal Safe owner-management ABI for signer-set change encoding.
// Param names chosen to be valid Rust identifiers (no leading underscores)
// so the generated `sol!` structs have ergonomic field names.
sol! {
    #[allow(missing_docs)]
    #[sol(rpc)]
    interface ISafe {
        function addOwnerWithThreshold(address owner, uint256 threshold) external;
        function removeOwner(address prevOwner, address owner, uint256 threshold) external;
        function swapOwner(address prevOwner, address oldOwner, address newOwner) external;
        function changeThreshold(uint256 threshold) external;
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HotMultisigError {
    #[error("rpc failure: {0}")]
    Rpc(String),
    #[error("invalid address: {0}")]
    Address(String),
    #[error("encoding failure: {0}")]
    Encoding(String),
}

/// Safe-compatible hot multisig adapter.
///
/// Holds only configuration + parsed addresses. The adapter never signs
/// or submits — co-signing happens off-chain via a Safe UI / CLI.
pub struct SafeHotMultisigAdapter {
    rpc_url: String,
    usdc_address: Address,
    safe_address: Address,
}

impl SafeHotMultisigAdapter {
    pub fn new(
        rpc_url: impl Into<String>,
        usdc_address: &str,
        safe_address: &str,
    ) -> Result<Self, HotMultisigError> {
        let usdc = Address::from_str(usdc_address)
            .map_err(|e| HotMultisigError::Address(format!("usdc: {e}")))?;
        let safe = Address::from_str(safe_address)
            .map_err(|e| HotMultisigError::Address(format!("safe: {e}")))?;
        Ok(Self {
            rpc_url: rpc_url.into(),
            usdc_address: usdc,
            safe_address: safe,
        })
    }

    /// Query the live USDC balance of the hot multisig via `balanceOf`.
    pub async fn query_balance_u128(&self) -> Result<u128, HotMultisigError> {
        let provider = ProviderBuilder::new().connect_http(
            self.rpc_url
                .parse()
                .map_err(|e| HotMultisigError::Rpc(format!("invalid RPC URL: {e}")))?,
        );
        let erc20 = IERC20::new(self.usdc_address, &provider);
        let raw: U256 = erc20
            .balanceOf(self.safe_address)
            .call()
            .await
            .map_err(|e| HotMultisigError::Rpc(format!("balanceOf failed: {e}")))?;
        // Cap at u128::MAX on the astronomically-unlikely U256 overflow path.
        Ok(u128::try_from(raw).unwrap_or(u128::MAX))
    }

    /// Encode an unsigned `transfer(cold_reserve, amount_usdc)` call for
    /// signers to co-sign off-chain. Returns `0x`-prefixed hex calldata.
    /// This adapter never submits — encoding only.
    pub fn encode_transfer_to_cold(
        &self,
        cold_reserve: &str,
        amount_usdc: u128,
    ) -> Result<String, HotMultisigError> {
        let to = Address::from_str(cold_reserve)
            .map_err(|e| HotMultisigError::Address(format!("cold_reserve: {e}")))?;
        let call = IERC20::transferCall {
            to,
            amount: U256::from(amount_usdc),
        };
        // `SolCall::abi_encode` prepends the 4-byte selector.
        let bytes = call.abi_encode();
        Ok(format!("0x{}", hex::encode(bytes)))
    }

    /// Deterministic Safe tx hash for offline signing.
    ///
    /// Placeholder: real EIP-712 Safe tx hash lands with PR-L5 (CLI signer
    /// onboarding). For now, keccak256(safe_address || nonce_be || calldata)
    /// gives a stable, test-friendly digest.
    pub fn compute_safe_tx_hash(
        &self,
        nonce: u64,
        calldata: &str,
    ) -> Result<[u8; 32], HotMultisigError> {
        use sha3::{Digest, Keccak256};
        let mut h = Keccak256::new();
        h.update(self.safe_address.as_slice());
        h.update(nonce.to_be_bytes());
        h.update(calldata.as_bytes());
        let mut out = [0u8; 32];
        out.copy_from_slice(&h.finalize());
        Ok(out)
    }

    pub fn safe_address(&self) -> &Address {
        &self.safe_address
    }
    pub fn usdc_address(&self) -> &Address {
        &self.usdc_address
    }
    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }

    // ── Safe signer-set encoders ────────────────────────────────────────────
    // Each returns the raw `0x`-prefixed ABI-encoded calldata for a Safe
    // owner-management call. Signing/submission is strictly off-chain.

    pub fn encode_add_owner(
        &self,
        new_owner: &str,
        new_threshold: u64,
    ) -> Result<String, HotMultisigError> {
        let owner = Address::from_str(new_owner)
            .map_err(|e| HotMultisigError::Address(format!("new_owner: {e}")))?;
        let call = ISafe::addOwnerWithThresholdCall {
            owner,
            threshold: U256::from(new_threshold),
        };
        Ok(format!("0x{}", hex::encode(call.abi_encode())))
    }

    pub fn encode_remove_owner(
        &self,
        prev_owner: &str,
        owner: &str,
        new_threshold: u64,
    ) -> Result<String, HotMultisigError> {
        let prev = Address::from_str(prev_owner)
            .map_err(|e| HotMultisigError::Address(format!("prev_owner: {e}")))?;
        let owner_addr = Address::from_str(owner)
            .map_err(|e| HotMultisigError::Address(format!("owner: {e}")))?;
        let call = ISafe::removeOwnerCall {
            prevOwner: prev,
            owner: owner_addr,
            threshold: U256::from(new_threshold),
        };
        Ok(format!("0x{}", hex::encode(call.abi_encode())))
    }

    pub fn encode_swap_owner(
        &self,
        prev_owner: &str,
        old_owner: &str,
        new_owner: &str,
    ) -> Result<String, HotMultisigError> {
        let prev = Address::from_str(prev_owner)
            .map_err(|e| HotMultisigError::Address(format!("prev_owner: {e}")))?;
        let old = Address::from_str(old_owner)
            .map_err(|e| HotMultisigError::Address(format!("old_owner: {e}")))?;
        let new_ = Address::from_str(new_owner)
            .map_err(|e| HotMultisigError::Address(format!("new_owner: {e}")))?;
        let call = ISafe::swapOwnerCall {
            prevOwner: prev,
            oldOwner: old,
            newOwner: new_,
        };
        Ok(format!("0x{}", hex::encode(call.abi_encode())))
    }

    pub fn encode_change_threshold(&self, new_threshold: u64) -> Result<String, HotMultisigError> {
        let call = ISafe::changeThresholdCall {
            threshold: U256::from(new_threshold),
        };
        Ok(format!("0x{}", hex::encode(call.abi_encode())))
    }
}

// ── HotColdReserveOracle ─────────────────────────────────────────────────────

/// Live reserve oracle pairing cold-reserve contract reads with hot-multisig
/// balance reads. Implements `urace_economics::ReserveOracle` so the backing
/// invariant can gate subsidy claims against real on-chain balances.
pub struct HotColdReserveOracle {
    pub cold: crate::evm_alloy::ColdReserveClient,
    pub hot: SafeHotMultisigAdapter,
}

impl HotColdReserveOracle {
    pub fn new(cold: crate::evm_alloy::ColdReserveClient, hot: SafeHotMultisigAdapter) -> Self {
        Self { cold, hot }
    }
}

impl urace_economics::ReserveOracle for HotColdReserveOracle {
    fn query_reserves(&self) -> Result<(u128, u128), urace_economics::ReserveOracleError> {
        // block_on from inside a tokio runtime is not supported — require one.
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| urace_economics::ReserveOracleError::Rpc("no tokio runtime".into()))?;
        let cold = handle
            .block_on(self.cold.query_balance_u128())
            .map_err(|e| urace_economics::ReserveOracleError::Rpc(e.to_string()))?;
        let hot = handle
            .block_on(self.hot.query_balance_u128())
            .map_err(|e| urace_economics::ReserveOracleError::Rpc(e.to_string()))?;
        Ok((cold, hot))
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const USDC: &str = "0xdAC17F958D2ee523a2206206994597C13D831ec7";
    const SAFE: &str = "0x1234567890123456789012345678901234567890";
    const COLD: &str = "0xAbCdEf0000000000000000000000000000000001";
    const RPC: &str = "https://example.invalid";

    fn adapter() -> SafeHotMultisigAdapter {
        SafeHotMultisigAdapter::new(RPC, USDC, SAFE).unwrap()
    }

    #[test]
    fn encode_transfer_has_erc20_selector_and_padded_args() {
        let a = adapter();
        let hex = a.encode_transfer_to_cold(COLD, 1_000_000).unwrap();
        // keccak256("transfer(address,uint256)")[0..4] = 0xa9059cbb
        assert!(
            hex.starts_with("0xa9059cbb"),
            "expected transfer selector prefix, got {}",
            &hex[..12.min(hex.len())]
        );
        // selector (4) + address padded (32) + uint256 (32) = 68 bytes → 136 hex + "0x"
        assert_eq!(hex.len(), 2 + 4 * 2 + 32 * 2 + 32 * 2);
        // Address is right-padded in the 32-byte slot: last 40 hex chars of the
        // address slot equal the lower-case hex of the recipient.
        let cold_lower = COLD.trim_start_matches("0x").to_lowercase();
        assert!(
            hex.contains(&cold_lower),
            "calldata must embed cold address"
        );
    }

    #[test]
    fn encode_transfer_rejects_bad_address() {
        let a = adapter();
        let err = a.encode_transfer_to_cold("not-an-address", 1).unwrap_err();
        assert!(matches!(err, HotMultisigError::Address(_)), "got {err:?}");
    }

    #[test]
    fn compute_safe_tx_hash_is_deterministic() {
        let a = adapter();
        let h1 = a.compute_safe_tx_hash(7, "0xdead").unwrap();
        let h2 = a.compute_safe_tx_hash(7, "0xdead").unwrap();
        assert_eq!(h1, h2);
    }

    #[test]
    fn compute_safe_tx_hash_differs_on_nonce() {
        let a = adapter();
        let h1 = a.compute_safe_tx_hash(7, "0xdead").unwrap();
        let h2 = a.compute_safe_tx_hash(8, "0xdead").unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn compute_safe_tx_hash_differs_on_calldata() {
        let a = adapter();
        let h1 = a.compute_safe_tx_hash(1, "0xaa").unwrap();
        let h2 = a.compute_safe_tx_hash(1, "0xbb").unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn new_rejects_garbage_usdc_address() {
        let err = SafeHotMultisigAdapter::new(RPC, "garbage", SAFE).unwrap_err();
        assert!(matches!(err, HotMultisigError::Address(_)), "got {err:?}");
    }

    #[test]
    fn new_rejects_garbage_safe_address() {
        let err = SafeHotMultisigAdapter::new(RPC, USDC, "0xzzz").unwrap_err();
        assert!(matches!(err, HotMultisigError::Address(_)), "got {err:?}");
    }

    #[test]
    fn accessors_return_stored_values() {
        let a = adapter();
        assert_eq!(a.rpc_url(), RPC);
        assert_eq!(
            &a.usdc_address().to_string().to_lowercase(),
            &USDC.to_lowercase()
        );
        assert_eq!(
            &a.safe_address().to_string().to_lowercase(),
            &SAFE.to_lowercase()
        );
    }

    #[tokio::test]
    async fn query_balance_rpc_error_path() {
        // Bogus URL — must return HotMultisigError::Rpc, never panic.
        let a = SafeHotMultisigAdapter::new("http://127.0.0.1:1", USDC, SAFE).unwrap();
        let err = a.query_balance_u128().await.unwrap_err();
        assert!(matches!(err, HotMultisigError::Rpc(_)), "got {err:?}");
    }
}
