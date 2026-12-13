//! Sprint 192 — EVM contract deployment to testnet.
//!
//! Requires `EVM_RPC_URL` and `EVM_DEPLOYER_KEY` env vars.
//! Without them the test is `#[ignore]`'d and the suite passes.

use urace_settlement::evm::EvmSettlementAdapter;

#[ignore = "requires EVM_RPC_URL and EVM_DEPLOYER_KEY env vars"]
#[test]
fn evm_testnet_deploy_env_gated() {
    let rpc_url = std::env::var("EVM_RPC_URL").expect("EVM_RPC_URL required");
    let deployer_key = std::env::var("EVM_DEPLOYER_KEY").expect("EVM_DEPLOYER_KEY required");
    let chain_id: u64 = std::env::var("EVM_CHAIN_ID")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(11155111); // default: Sepolia

    // Deploy the ERC-20 stub contract
    let contract_address =
        EvmSettlementAdapter::deploy_contract(&rpc_url, &deployer_key, chain_id)
            .expect("deploy_contract must succeed");

    // Assert non-zero contract address
    assert!(
        !contract_address.is_empty(),
        "contract_address must not be empty"
    );
    assert_ne!(
        contract_address,
        "0x0000000000000000000000000000000000000000",
        "contract_address must not be zero address"
    );
    assert!(
        contract_address.starts_with("0x") && contract_address.len() == 42,
        "contract_address must be 0x + 40 hex chars, got: {contract_address}"
    );

    // Write to state/evm_testnet_contract.json
    let state_dir = std::path::Path::new("state");
    if state_dir.exists() {
        let json = serde_json::json!({
            "network": "env-gated",
            "contract_address": contract_address,
            "deployed_at": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });
        std::fs::write(
            state_dir.join("evm_testnet_contract.json"),
            serde_json::to_string_pretty(&json).unwrap(),
        )
        .ok();
    }

    println!("Deployed contract address: {contract_address}");
}
