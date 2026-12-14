# Sprint 277 — Wire `urace work list` and `urace crc apply` stubs

**Date:** 2026-12-13  **Closes:** G209  **Status:** Done

`handle_work_list()` in `cli_integration.rs` queries `RuntimeHandle` for current `WorkMarket` bids and queued work items via live `LoopContext`; exits non-zero when daemon not running; `handle_crc_apply()` in `cli_runtime.rs` reads CRC record from `state/crc.jsonl`, applies delta via `AcceptedStateResolver::apply_crc(crc_id)`, emits `CrcApplied` audit event; exits non-zero with informative error when no CRC records exist; tests `work_list_returns_data_from_runtime` and `crc_apply_emits_audit_event`.
