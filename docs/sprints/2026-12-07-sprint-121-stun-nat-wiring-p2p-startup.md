# Sprint 121 — Wire NAT type detection into P2P service startup

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Integrate NAT type detection (double-STUN probe) into P2P service startup so the daemon knows whether it can accept inbound peer connections, and warn operators running Symmetric NAT that relay mode is required.

## Background

`urace-net/src/nat.rs` exports `check_nat(stun_servers: &[&str]) -> NatCheckResult` and classifies results as `Open`, `FullCone`, `Symmetric`, or `Unknown`. `P2PService::start_async()` already probes STUN for external address (`probe_external_addr()`, lines 276–296) but does not perform full NAT classification. `P2PServiceStatus` (line 92) has no `nat_type` field. Operators on Symmetric NAT have no warning that direct inbound connections will fail.

## Changes required

### `urace-p2p/src/p2p_service.rs`

Add `nat_check: Option<urace_net::nat::NatCheckResult>` field to `P2PService` struct; initialize to `None` in `new()`. Add public accessor `pub fn nat_check(&self) -> Option<&urace_net::nat::NatCheckResult>`.

In `start_async()`, after the existing STUN probe block (line 296), call `urace_net::nat::check_nat(DEFAULT_STUN_SERVERS).await`, log at `warn!` on `Symmetric`, log at `info!` otherwise, and store in `self.nat_check`.

Extend `P2PServiceStatus` with `pub nat_type: Option<NatType>` and populate it in `P2PService::status()`.

### `urace/src/main.rs`

In `handle_doctor()`, when `ctx.p2p_service.is_some()`, acquire the lock and emit `NAT type : <value>` or `"Unknown (probe pending)"` if `nat_check` is `None`.

## Acceptance criteria

```sh
cargo build -p urace-net
cargo build -p urace-p2p
urace run --p2p 2>&1 | grep "NAT type detected"
urace doctor --json | jq '.[] | select(.key=="nat_type")'
```

## What this closes

G80 (closed). `check_nat()` exists in `urace-net/src/nat.rs` but `P2PService.start_async()` never calls it. Operators running Symmetric NAT receive no warning and cannot understand why inbound peer connections fail. This sprint makes NAT type visible at startup and surfaces it in `urace doctor`, closing the observability gap at the point where it matters.

## Dependencies

Requires `urace_net::nat::{check_nat, DEFAULT_STUN_SERVERS, NatType, NatCheckResult}` to be public (already are). Requires tokio async runtime (already present in `start_async()`).
