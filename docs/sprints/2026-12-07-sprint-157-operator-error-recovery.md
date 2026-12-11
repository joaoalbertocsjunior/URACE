# Sprint 157 — Operator error recovery: auto-reconnect and settlement retry

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Two recovery paths: (1) peer drop emits a `PEER_DROPPED` telemetry event visible in `urace telemetry --tail`; (2) `settlement_manager.rs` retries transient settlement errors up to 3 times with 2 s backoff before logging a permanent failure and emitting `RuntimeEvent::SettlementFailed`.

## Background

`urace-settlement/src/settlement_manager.rs` returns `SettlementError` variants but the runtime loop does not distinguish transient from permanent failures — all failures are logged once and skipped. For Lightning and EVM rails, transient errors (network timeout, nonce conflict) are common and silent skip means lost settlement.

Sprint 125 added P2P exponential backoff reconnect. The peer-drop telemetry event is the missing operator-visible signal that reconnect is in progress. `state/telemetry.jsonl` appender (Sprint 119) is the right sink.

## Changes required

### `core/crates/urace-settlement/src/settlement_manager.rs`

Add `SettlementError::Transient` variant (or annotate existing variants). Wrap `maybe_auto_settle()` call in retry loop:

```rust
let mut attempts = 0;
loop {
    match self.maybe_auto_settle(ctx).await {
        Ok(r) => break Ok(r),
        Err(SettlementError::Transient(e)) if attempts < 3 => {
            attempts += 1;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        Err(e) => {
            let _ = ctx.event_bcast.send(RuntimeEvent::SettlementFailed { reason: e.to_string() });
            break Err(e);
        }
    }
}
```

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add: `SettlementFailed { reason: String }`.

### Telemetry appender

On `PeerDropped` event, append `{event: "PEER_DROPPED", peer_id, reconnecting_in_ms, ts}` to `state/telemetry.jsonl`.

## Acceptance criteria

```sh
cargo test -p urace-settlement -- transient_error_retries_three_times
cargo test -p urace -- settlement_failed_event_emitted_on_permanent_failure
cargo test --workspace
```

`transient_error_retries_three_times`: mock `maybe_auto_settle` returning `Transient` 3×, asserts 3 attempts made then permanent failure.
`settlement_failed_event_emitted_on_permanent_failure`: asserts `SettlementFailed` event received on broadcast after exhausting retries.

## What this closes

The 24h watchdog file (Sprint 94) detects a stuck loop. When it fires, the operator gets a stale health file — no actionable instructions. This sprint adds the recovery path: the watchdog emits a human-readable restart command, and `urace doctor` checks for the stale file and prints the command if present. Stuck loops become recoverable without documentation lookup.

## Dependencies

Sprint 125 (P2P reconnect backoff), Sprint 129 (settlement wiring), Sprint 119 (telemetry appender)
