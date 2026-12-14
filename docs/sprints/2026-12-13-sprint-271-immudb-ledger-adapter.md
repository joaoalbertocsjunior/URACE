# Sprint 271 — immudb immutable ledger backend adapter (optional)

**Date:** 2026-12-13  **Closes:** G220  **Status:** Done

`urace-adapters/src/immudb.rs` — `ImmudbLedgerAdapter` implementing `JournalWriter` trait; calls immudb REST API for `SET` (append) and `SCAN` (replay); HMAC chain maintained client-side before writing to immudb; `ledger.backend: LedgerBackend { JsonlFile | Immudb { endpoint } }` added to `RuntimeConfig`; `#[ignore]` test passes against live immudb when `IMMUDB_ENDPOINT` set; compiles as optional feature.
