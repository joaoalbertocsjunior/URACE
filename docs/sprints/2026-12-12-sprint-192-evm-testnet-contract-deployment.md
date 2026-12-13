# Sprint 192 — EVM contract deployment to testnet

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

`scripts/deploy_evm_testnet.sh` currently deploys to hardhat local only. Extend it with a `--network mumbai` (Polygon Mumbai) or `--network sepolia` flag for public testnet deployment. Add an `evm_testnet_deploy_env_gated` test that reads `EVM_RPC_URL` and `EVM_DEPLOYER_KEY` env vars, deploys the ERC-20 stub contract, and asserts a non-zero contract address is returned. The deployed contract address is written to `state/evm_testnet_contract.json` (gitignored) for downstream tests in Sprint 193.

## Background

- `scripts/deploy_evm_testnet.sh` — existing script (Sprint 137/G93); hardhat-only, no public testnet path
- `urace-settlement/src/evm.rs` — `EvmSettlementAdapter`; contract address read from operator config
- `urace-settlement/tests/evm_testnet_e2e.rs` — existing env-gated test (Sprint 138/G94); assumes pre-deployed contract
- `state/evm_testnet_contract.json` — new state file; gitignored

## Changes required

### `scripts/deploy_evm_testnet.sh`

Add `--network <name>` flag handling. Network presets:
- `local` (default): `RPC_URL=http://localhost:8545`, `CHAIN_ID=31337`
- `mumbai`: `RPC_URL=${EVM_RPC_URL:-https://rpc-mumbai.maticvigil.com}`, `CHAIN_ID=80001`
- `sepolia`: `RPC_URL=${EVM_RPC_URL:-https://rpc.sepolia.org}`, `CHAIN_ID=11155111`

After deployment, write the contract address to `state/evm_testnet_contract.json`:
```json
{"network": "<name>", "contract_address": "0x...", "deployed_at": "<unix_timestamp>"}
```

Add prerequisite check: if `EVM_DEPLOYER_KEY` not set, exit with error message `"EVM_DEPLOYER_KEY must be set for testnet deployment"`.

### `urace-settlement/tests/evm_deploy.rs`

New test file. Test `evm_testnet_deploy_env_gated` marked `#[ignore]`:
```
1. Read EVM_RPC_URL and EVM_DEPLOYER_KEY from env
2. Call EvmSettlementAdapter::deploy_contract(&rpc_url, &deployer_key, chain_id)
3. Assert returned contract address is non-zero (not 0x000...000)
4. Write address to state/evm_testnet_contract.json
```

`deploy_contract()` is a new method on `EvmSettlementAdapter` that sends the ERC-20 bytecode via `eth_sendRawTransaction`, waits for receipt, and returns the `contractAddress` field.

## Acceptance criteria

```sh
# With EVM_RPC_URL and EVM_DEPLOYER_KEY set:
cargo test -p urace-settlement --test evm_deploy -- evm_testnet_deploy_env_gated
# Without env vars: test is #[ignore]'d and suite passes
cargo test -p urace-settlement --test evm_deploy
```

## What this closes

G142 — EVM deployment is limited to hardhat local; there is no scripted path to deploy the ERC-20 contract to a public testnet, so operators cannot test EVM settlement against real infrastructure.

## Dependencies

None
