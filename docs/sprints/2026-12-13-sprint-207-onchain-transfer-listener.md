# Sprint 207 — On-chain Transfer event listener + reputation boost

**Date:** 2026-12-13  **Closes:** G157

TransferEvent struct; poll_transfer_events() via eth_getLogs.
update_reputation_from_onchain_transfer() on ReputationStore — boost proportional to amount, capped at 10.0.
3 tests: boost applied, capped at 10.0, no-rpc returns empty.
