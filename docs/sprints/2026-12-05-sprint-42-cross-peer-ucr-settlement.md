# Sprint 42 — Cross-Peer UCR Settlement

**Date:** 2026-12-05  
**Branch:** main

## Goal

Close G1: after P2P task success the daemon debits UCR from its own wallet but never
credits the remote peer. The economic incentive for P2P participation is absent.

## Changes

### `urace-audit-types/src/kinds.rs`
- Added `P2PPeerCredited` audit kind for the settlement credit event.

### `core/crates/urace/src/runtime_loop.rs`
- After the `credit_ledger.debit("daemon", bid_ucr, "p2p_borrow", ...)` block (F8),
  added a §62z-gated credit to `peer.peer_id`:
  - `resolve_with_config` with scope `"settlement"` and `financial_operations` objective.
  - On `AutonomouslyAuthorized`: `credit_ledger.credit(peer_id, bid_ucr, "p2p_earn", ...)`.
  - On denial: logs `warn!` + records `SettlementDenied` audit event (same pattern as
    `handle_mint_signal` settlement gate at line ~2140).
  - On `credit` error `PeerCapExceeded`: logs warn, does not fail the task (peer cap is a
    sybil deterrent; the work was done and the client already debited).
  - On other credit error: logs warn, records `LedgerEntry` audit event with error detail.
  - Emits `P2PPeerCredited` audit event on success.

## Invariants preserved

- §62z financial gate: scope `"settlement"`, requires `financial_operations` delegation.
- Append-only ledger: credit goes through `journal.append("CREDIT", ...)` same as all entries.
- Peer cap: `PEER_CAP` enforced by `credit_ledger.credit`; cap-exceeded is logged not panicked.
- Debit already occurred (client paid); credit is best-effort on the earning side — consistent
  with the existing pattern where settlement failure skips but doesn't reverse the cycle.
