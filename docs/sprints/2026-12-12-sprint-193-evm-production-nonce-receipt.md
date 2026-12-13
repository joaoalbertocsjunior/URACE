# Sprint 193 — EVM production nonce + receipt + error handling

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

`EvmSettlementAdapter` seeds nonce from chain (closed in the EVM-nonce-footgun gap) but receipt polling has no retry on RPC timeout and no gas price estimation. Three additions: (1) `poll_receipt_with_retry()` — 3 attempts, 2s backoff, returns `EvmError::ReceiptTimeout` on failure. (2) `estimate_gas_price()` — calls `eth_gasPrice` RPC, adds 10% buffer, used in `build_signed_erc20_tx_raw`. (3) `EvmError::InsufficientFunds` variant when wallet balance is less than estimated gas cost. The receipt retry test uses a mock RPC that returns null twice then a valid receipt — no env gating needed.

## Background

- `urace-settlement/src/evm.rs` — `EvmSettlementAdapter`; `poll_receipt()` has single attempt with no retry; `build_signed_erc20_tx_raw` uses caller-supplied gas price
- `urace-settlement/src/chain_anchor.rs` — `ChainAnchorAdapter` seeds nonce from chain via `eth_getTransactionCount`
- `urace-settlement/tests/evm_production.rs` — new test file this sprint

## Changes required

### `urace-settlement/src/evm.rs`

**`poll_receipt_with_retry(tx_hash: &str, max_attempts: u32, backoff_ms: u64) -> Result<EvmReceipt, EvmError>`**:
- Loop up to `max_attempts` times
- On null response: sleep `backoff_ms` and retry
- On valid receipt: return `Ok(receipt)`
- After exhausting attempts: return `Err(EvmError::ReceiptTimeout { tx_hash: tx_hash.to_string() })`

Replace existing single-attempt `poll_receipt()` call sites with `poll_receipt_with_retry(hash, 3, 2000)`.

**`estimate_gas_price(rpc_url: &str) -> Result<u64, EvmError>`**:
- Call `eth_gasPrice` JSON-RPC
- Parse hex result to u64
- Return `result * 110 / 100` (10% buffer)
- Callers that previously hardcoded gas price now call this method; fallback to a compile-time constant if RPC call fails

**`EvmError::InsufficientFunds { balance_wei: u64, required_wei: u64 }`**:
- Added to the `EvmError` enum
- Checked in `settle()` before submitting: query `eth_getBalance`, compute required gas = `gas_limit * gas_price_gwei * 1e9`; if balance < required, return this error

### `urace-settlement/src/chain_anchor.rs`

No structural change. Document that nonce seeding already uses `eth_getTransactionCount` (closed gap).

### `urace-settlement/tests/evm_production.rs`

New test file. Test `evm_receipt_retry_on_timeout` using a mock HTTP server (via `wiremock` or `httpmock`):
1. Configure mock to return `{"result": null}` for the first two `eth_getTransactionReceipt` calls
2. Configure mock to return a valid receipt on the third call
3. Call `poll_receipt_with_retry("0xabc", 3, 10)` (10ms backoff for fast test)
4. Assert the receipt is returned successfully (not an error)

## Acceptance criteria

```sh
cargo test -p urace-settlement --test evm_production -- evm_receipt_retry_on_timeout
```

## What this closes

G143 — EVM receipt polling has no retry on RPC timeout; there is no gas price estimation, so transactions may fail silently with underpriced gas on congested testnets; `InsufficientFunds` condition produces an opaque RPC error rather than an actionable message.

## Dependencies

Sprint 192
