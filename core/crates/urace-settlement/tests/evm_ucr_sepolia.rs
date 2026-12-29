//! Sprint 205 — UCR ERC20 contract deploy to Polygon Sepolia (Amoy testnet).

use urace_settlement::evm::{
    ContractEntry, ContractRegistry, POLYGON_AMOY_CHAIN_ID, POLYGON_AMOY_RPC,
    POLYGON_ERC20_GAS_LIMIT, UCR_TOKEN_NAME,
};

/// Verify UCR contract can be registered and looked up in ContractRegistry.
/// No live RPC required.
#[test]
fn ucr_erc20_contract_deploy() {
    let ucr_address = "0xABCDEF0123456789ABCDEF0123456789ABCDEF01";

    let mut registry = ContractRegistry::new();
    registry.register(ContractEntry {
        name: UCR_TOKEN_NAME.to_owned(),
        address: ucr_address.to_owned(),
        chain_id: POLYGON_AMOY_CHAIN_ID,
        gas_limit: POLYGON_ERC20_GAS_LIMIT,
    });

    let entry = registry
        .get(UCR_TOKEN_NAME, POLYGON_AMOY_CHAIN_ID)
        .expect("UCR contract must be registered on Amoy");

    assert_eq!(entry.name, UCR_TOKEN_NAME);
    assert_eq!(entry.chain_id, POLYGON_AMOY_CHAIN_ID);
    assert!(entry.gas_limit > 0);
    assert!(entry.address.starts_with("0x") && entry.address.len() == 42);

    // Build EvmConfig from registry
    let cfg = registry
        .evm_config_for(
            UCR_TOKEN_NAME,
            POLYGON_AMOY_CHAIN_ID,
            Some(POLYGON_AMOY_RPC.to_owned()),
        )
        .expect("EvmConfig must be buildable from registry");
    assert_eq!(cfg.chain_id, POLYGON_AMOY_CHAIN_ID);
    assert_eq!(cfg.contract_address.as_deref(), Some(ucr_address));
}

/// Live deploy to Polygon Amoy — requires EVM_RPC_URL and EVM_DEPLOYER_KEY.
#[test]
#[ignore = "requires EVM_RPC_URL and EVM_DEPLOYER_KEY pointing at Polygon Amoy"]
fn evm_ucr_sepolia_live_deploy() {
    use urace_settlement::evm::EvmSettlementAdapter;

    let rpc_url = std::env::var("EVM_RPC_URL").expect("EVM_RPC_URL required");
    let deployer_key = std::env::var("EVM_DEPLOYER_KEY").expect("EVM_DEPLOYER_KEY required");

    let contract_address =
        EvmSettlementAdapter::deploy_contract(&rpc_url, &deployer_key, POLYGON_AMOY_CHAIN_ID)
            .expect("deploy_contract must succeed on Amoy");

    assert!(
        contract_address.starts_with("0x") && contract_address.len() == 42,
        "contract_address must be 0x + 40 hex chars: {contract_address}"
    );
    assert_ne!(
        contract_address,
        "0x0000000000000000000000000000000000000000"
    );

    // Record deployed address
    let json = serde_json::json!({
        "network": "polygon-amoy",
        "chain_id": POLYGON_AMOY_CHAIN_ID,
        "token": UCR_TOKEN_NAME,
        "contract_address": contract_address,
        "deployed_at": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
    });
    if let Ok(s) = serde_json::to_string_pretty(&json) {
        std::fs::write("state/ucr_erc20_contract.json", s).ok();
    }
    println!("UCR ERC20 deployed at: {contract_address}");
}
