# Sprint 279 — Implement `is_paid()` properly and EVM real UCR bytecode

**Date:** 2026-12-13  **Closes:** G211  **Status:** Done

`is_paid()` in `urace-exchange/src/feature_policy.rs` checks `FeatureEquityLedger` for a valid non-expired `ReassemblyKey` for the requesting `peer_id` — returns `true` only if equity record exists; hardcoded `false` removed; `deploy_contract()` in `urace-settlement/src/evm.rs` uses real UCR ERC-20 bytecode hex constant compiled from the contract ABI (defined alongside `UCR_TOKEN_NAME`/`POLYGON_AMOY_CHAIN_ID`) — stub "minimal bytecode" comment removed; test verifies `is_paid()` false without equity and true after `acquire()`.
