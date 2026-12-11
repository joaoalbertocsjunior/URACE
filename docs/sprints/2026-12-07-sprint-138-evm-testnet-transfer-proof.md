# Sprint 138 — EVM testnet transfer proof (env-gated)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Create an environment-gated integration test that submits a real ERC-20 transfer to Polygon Mumbai and verifies receipt via `eth_getTransactionReceipt`.

## Background

Test only runs when `EVM_TESTNET_RPC` and `EVM_PRIVATE_KEY` are both set. The existing `submit_live_blocking()` and `build_signed_erc20_tx()` are already complete. `get_receipt_blocking()` must exist or be added to `EvmSettlementAdapter`. The test workflow: build adapter → seed nonce from chain → build signed tx → submit → poll receipt for 30 seconds.

## Changes required

### `urace-settlement/tests/evm_testnet_e2e.rs` (new file)

Helper `get_testnet_config() -> Option<(rpc_url, contract_addr, chain_id)>`: reads `EVM_TESTNET_RPC`, `EVM_CONTRACT_ADDR`, `EVM_CHAIN_ID` from env; returns `None` if any missing.

Test `evm_testnet_transfer_to_receipt` (skips if `get_testnet_config()` returns `None` or `EVM_PRIVATE_KEY` absent):

1. Build `EvmSettlementAdapter` from env config.
2. Seed nonce via `adapter.seed_nonce_from_chain(sender_addr)`.
3. Call `build_signed_erc20_tx(&key_bytes, recipient, amount, &contract_addr, chain_id, nonce, gas_price)`.
4. Submit via `adapter.submit_live_blocking(&raw_tx)` — assert `tx_hash` non-empty.
5. Poll `adapter.get_receipt_blocking(&tx_hash)` every 500ms for up to 30s.
6. Assert receipt `status == 1`.

## Acceptance criteria

```sh
# skips gracefully without env vars
cargo test -p urace-settlement --test evm_testnet_e2e
# runs full transfer with env vars
EVM_TESTNET_RPC=https://... EVM_CONTRACT_ADDR=0x... EVM_PRIVATE_KEY=0x... \
    cargo test -p urace-settlement --test evm_testnet_e2e -- --ignored
```

Receipt `status = 1` within 30 seconds.

## What this closes

The EVM transfer path in `evm.rs` exists but has never been tested against a real or testnet RPC endpoint. The settlement claim for the EVM rail is unproven without at least one real transaction confirmed on-chain. This test is that proof.

## Dependencies

Sprint 137 (EVM testnet deployment script and env setup). Requires `get_receipt_blocking()` on `EvmSettlementAdapter`.
