//! Environment-gated EVM testnet transfer proof.
//!
//! Skips gracefully unless EVM_TESTNET_RPC, EVM_CONTRACT_ADDR, and EVM_PRIVATE_KEY are set.
//!
//! Run the full flow:
//!   EVM_TESTNET_RPC=https://... EVM_CONTRACT_ADDR=0x... EVM_PRIVATE_KEY=0x... \
//!     cargo test -p urace-settlement --test evm_testnet_e2e -- --ignored

use urace_settlement::evm::{build_signed_erc20_tx, EvmConfig, EvmSettlementAdapter};

fn get_testnet_config() -> Option<(String, String, u64)> {
    let rpc_url = std::env::var("EVM_TESTNET_RPC").ok()?;
    let contract_addr = std::env::var("EVM_CONTRACT_ADDR").ok()?;
    let chain_id = std::env::var("EVM_CHAIN_ID")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(80001); // Mumbai default
    Some((rpc_url, contract_addr, chain_id))
}

/// Submit a real ERC-20 transfer to a testnet and confirm receipt status = 1.
///
/// Requires:
///   EVM_TESTNET_RPC — JSON-RPC endpoint (e.g. Polygon Mumbai)
///   EVM_CONTRACT_ADDR — deployed ERC-20 contract address (0x + 40 hex)
///   EVM_PRIVATE_KEY — sender private key (0x-prefixed hex, 32 bytes)
///
/// Run with: cargo test -p urace-settlement --test evm_testnet_e2e -- --ignored
#[test]
#[ignore = "requires EVM_TESTNET_RPC, EVM_CONTRACT_ADDR, and EVM_PRIVATE_KEY env vars"]
fn evm_testnet_transfer_to_receipt() {
    let (rpc_url, contract_addr, chain_id) = match get_testnet_config() {
        Some(c) => c,
        None => {
            eprintln!("EVM_TESTNET_RPC / EVM_CONTRACT_ADDR not set — skipping");
            return;
        }
    };

    let private_key_hex = match std::env::var("EVM_PRIVATE_KEY") {
        Ok(k) => k,
        Err(_) => {
            eprintln!("EVM_PRIVATE_KEY not set — skipping");
            return;
        }
    };

    // Decode private key bytes (strip optional 0x prefix).
    let key_hex = private_key_hex.trim_start_matches("0x");
    let key_bytes = hex::decode(key_hex).expect("EVM_PRIVATE_KEY must be valid hex");
    assert_eq!(key_bytes.len(), 32, "EVM_PRIVATE_KEY must be 32 bytes");

    // Build adapter.
    let config = EvmConfig {
        rpc_url: Some(rpc_url.clone()),
        chain_id,
        contract_address: Some(contract_addr.clone()),
        token_settlement: true,
        default_gas_price_gwei: urace_settlement::evm::POLYGON_GAS_PRICE_GWEI,
        default_gas_limit: 300_000,
    };
    let adapter = EvmSettlementAdapter::new(config);

    // Derive sender address from private key (keccak of uncompressed public key).
    let sender_addr = derive_address_from_key(&key_bytes);

    // Seed nonce from chain.
    let nonce = adapter
        .seed_nonce_from_chain(&sender_addr)
        .expect("seed_nonce_from_chain");

    // Build signed tx — send 1 token unit to a burn address for testing.
    let recipient = "0x000000000000000000000000000000000000dEaD";
    let amount: u128 = 1;
    let raw_tx = build_signed_erc20_tx(
        &key_bytes,
        recipient,
        amount,
        &contract_addr,
        chain_id,
        nonce,
        urace_settlement::evm::POLYGON_GAS_PRICE_GWEI,
    )
    .expect("build_signed_erc20_tx");

    // Submit transaction.
    let tx_hash = adapter
        .submit_live_blocking(&raw_tx)
        .expect("submit_live_blocking");
    assert!(!tx_hash.is_empty(), "tx_hash must be non-empty");
    println!("submitted tx: {tx_hash}");

    // Poll for receipt — 500 ms intervals, 30 s timeout.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut receipt = None;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(r)) = adapter.get_receipt_blocking(&tx_hash) {
            receipt = Some(r);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    let receipt = receipt.expect("receipt must arrive within 30s");
    let status = receipt
        .get("status")
        .and_then(|s| s.as_str())
        .unwrap_or("0x0");
    assert_eq!(
        status, "0x1",
        "receipt status must be 0x1 (success), got: {receipt}"
    );
    println!("confirmed: status={status}");
}

/// Derive an Ethereum address from a 32-byte private key.
fn derive_address_from_key(key_bytes: &[u8]) -> String {
    use k256::ecdsa::SigningKey;
    use sha3::{Digest, Keccak256};

    let signing_key = SigningKey::from_bytes(key_bytes.into()).expect("valid signing key");
    let verifying_key = signing_key.verifying_key();
    let uncompressed = verifying_key.to_encoded_point(false);
    // Skip the 0x04 prefix byte, hash the remaining 64 bytes.
    let pubkey_bytes = &uncompressed.as_bytes()[1..];
    let hash = Keccak256::digest(pubkey_bytes);
    format!("0x{}", hex::encode(&hash[12..]))
}
