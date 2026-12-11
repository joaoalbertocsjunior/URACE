# Sprint 124 — `urace status --network` subcommand

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Add a `--network` flag to `urace status` that emits P2P network state: peers connected, bootstrap status, NAT type, external address, DHT table size, and remote asset cache count.

## Background

`urace status` (line 277 in `urace/src/main.rs`) shows overall daemon state via `LoopStatus`. The `--full` flag (Sprint 115) adds extra fields. `P2PService` has `pub fn status() -> P2PServiceStatus` and `pub fn nat_check() -> Option<&NatCheckResult>` (Sprint 121), plus public fields `routing_table`, `async_routing_table`, `remote_asset_cache`, and `external_addr`. None of this is surfaced to operators.

## Changes required

### `urace/src/cli.rs`

Add `pub network: bool` to `StatusArgs` struct with `#[arg(long)]`.

### `urace/src/main.rs`

In `handle_status()`, when `args.network` and `ctx.p2p_service.is_some()`: acquire lock, call `guard.status()` and `guard.nat_check()`, emit table rows for `P2P status`, `Peers connected`, `Bootstrap`, `Relay only`, `NAT type`, `External addr`, `DHT table size`, `Remote cache`. Degrade gracefully when P2P is not enabled.

When `--json` is also set, emit a JSON object with keys: `p2p_running`, `peers_connected`, `bootstrap_connected`, `relay_only`, `nat_type`, `external_addr`, `dht_size`, `remote_cache_size`.

## Acceptance criteria

```sh
urace status --help | grep -A2 "\-\-network"
urace status --network --json | jq '.'
urace status --network --json | jq 'keys' | grep -q "nat_type"
# with daemon running:
urace status --network | grep "NAT type"
```

## What this closes

G83 (closed). `urace status` shows zero network information; peer count and NAT type are invisible to operators. Without this flag, diagnosing a node that is isolated or behind Symmetric NAT requires reading log files or adding debug prints. The `--network` flag makes the full P2P state machine observable in one command.

## Dependencies

Requires Sprint 121 (`nat_check()` accessor). Requires `KademliaTable::len()` to be public. No breaking changes to existing `urace status` output.
