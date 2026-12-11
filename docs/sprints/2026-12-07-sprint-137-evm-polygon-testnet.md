# Sprint 137 — EVM Polygon testnet deployment

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Provide operators with a deployment script and documentation for the EVM settlement rail so they can verify token transfers against a real testnet (Polygon Mumbai or equivalent).

## Background

`EvmSettlementAdapter.submit_live_blocking(raw_tx_hex)` (lines 330–389) already posts `eth_sendRawTransaction` to a configured `rpc_url` with 3-retry backoff. `build_signed_erc20_tx()` (lines 669–764) produces a signed EIP-155 transaction. The required env vars are `URACE_EVM_RPC_URL`, `URACE_EVM_CONTRACT_ADDR`, and `URACE_EVM_CHAIN_ID`. No deployment script or operator documentation exists.

## Changes required

### `scripts/deploy_evm_testnet.sh` (new, executable)

Accepts `NETWORK` arg (default `mumbai`). Reads `URACE_EVM_RPC_URL` and `URACE_EVM_PRIVATE_KEY` from env; exits with error if `URACE_EVM_PRIVATE_KEY` is unset. Outputs config env vars to `/tmp/evm_testnet.env` for use by Sprint 138 test.

### `urace-settlement/src/evm.rs`

Add deployment workflow docstring to `EvmConfig::from_env()`: (1) deploy ERC-20 to target network, (2) set env vars, (3) build adapter, (4) use `build_signed_erc20_tx()`, (5) call `submit_transfer()`. No code changes to production logic.

### `urace/src/main.rs` (optional)

Add CLI: `urace configure evm --rpc-url <url> --contract-address <addr> --chain-id <id>` writing to `~/.urace/config.toml`.

## Acceptance criteria

```sh
bash scripts/deploy_evm_testnet.sh mumbai  # outputs config env vars, exits 0
source /tmp/evm_testnet.env
# EvmSettlementAdapter builds with these vars
cargo test -p urace-settlement -- evm_config_from_env
```

## What this closes

EVM testnet deployment is undocumented. Operators cannot test the EVM rail without scripts that do not exist. Without a deployment workflow, the EVM transfer path in `evm.rs` is permanently untestable by operators, and Sprint 138's testnet proof test has no setup step.

## Dependencies

Sprint 136 (Lightning e2e). No code changes to `EvmSettlementAdapter` submission logic.
