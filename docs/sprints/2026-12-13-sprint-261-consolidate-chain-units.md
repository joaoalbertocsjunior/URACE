# Sprint 261 — Consolidate to_chain_units duplicate

**Date:** 2026-12-13  **Closes:** G207  **Status:** Done

`to_chain_units` and `from_chain_units` removed from `urace-economics/src/lib.rs` (lines 181–189) — 1:1 passthrough stubs duplicating `urace-ledger`; all callers updated to import from `urace-ledger`; `urace-economics` removed from workspace if now empty after this and Sprint 280; `cargo build --workspace` green with single definition.
