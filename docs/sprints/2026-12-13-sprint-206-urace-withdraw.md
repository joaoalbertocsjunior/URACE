# Sprint 206 — urace withdraw: ledger-to-chain bridge §62z-gated

**Date:** 2026-12-13  **Closes:** G156

Withdraw(WithdrawArgs) CLI command; handle_withdraw §62z-gated (financial_operations).
Submit via EvmSettlementAdapter::submit_transfer. WithdrawArgs: amount, to, network.
Tests: denied without delegation, authorized with default config.
