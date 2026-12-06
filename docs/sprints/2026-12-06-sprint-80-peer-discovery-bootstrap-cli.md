# Sprint 80 — Peer discovery bootstrap CLI

**Date:** 2026-12-06
**Status:** Planned

## Goal

Operators can bootstrap to a known peer in one command: `urace network bootstrap <peer_id@host:port>`. The command persists the peer to `config.network.bootstrap_peers` and triggers an immediate connection probe. `urace network peers` lists currently connected peers with their capability flags.

## Background

`P2PServiceConfig::bootstrap_peers` is a `Vec<String>` in format `"peer_id@host:port"` (p2p_service.rs:51). It is loaded from `RuntimeConfig::network.bootstrap_peers` (config.rs:196).

There is no `urace network` subcommand. Network settings are configured via `urace config set network.bootstrap_peers [...]` which requires JSON editing.

`P2PService::start_async` in `p2p_service.rs` sends `Ping` to each bootstrap peer on startup. There is no runtime "connect to peer" RPC that works after the daemon is already running.

The runtime loop's `LoopContext.p2p_service` is `Arc<tokio::sync::Mutex<P2PService>>`. To add a peer at runtime, the loop needs an IPC channel or the CLI reads/writes config and signals a restart.

## Gap

1. No `urace network` subcommand family.
2. No `urace network bootstrap <addr>` command.
3. No `urace network peers` command.
4. Bootstrap peers can only be set before daemon start, not at runtime.

## Changes required

### `core/crates/urace/src/cli.rs`

Add `Commands::Network { cmd: NetworkCommands }`.

Add `NetworkCommands` enum:
```rust
pub enum NetworkCommands {
    Bootstrap { addr: String },
    Peers,
    Status,
}
```

### `core/crates/urace/src/main.rs`

Add `handle_network(root, cmd, json)`:

**Bootstrap**: parses `peer_id@host:port`, adds to `config.network.bootstrap_peers`, saves config to `~/.urace/config.yaml`, then sends `Ping` via a one-shot `UdpTransport` to `host:port` and reports `reachable`/`unreachable`.

**Peers**: reads `~/.urace/state/p2p_peers.json` (a file the daemon should write each cycle with live peer state) and prints peer IDs, addresses, capability flags.

**Status**: reads P2P state from `LoopStatus` (add `p2p_peer_count: usize` field to `LoopStatus`).

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopStatus`

Add `p2p_peer_count: usize`.

### `core/crates/urace/src/runtime_loop/cycle.rs` — `run_one_cycle`

After cycle completes, if `ctx.p2p_service.is_some()`, write current peer list to `state/p2p_peers.json`.

## Acceptance criteria

```sh
urace network bootstrap "abc123@127.0.0.1:7302"
# → "Peer added to bootstrap list; probe: unreachable (not running)"

urace network peers
# → table of peer_id | addr | executor | storage

urace network status
# → "P2P: enabled | peers: N | port: 7301"

cargo test -p urace -- network_bootstrap_command
cargo test  # workspace green
```

## Dependencies

Sprint 56 (doctor checks pattern), Sprint 47 (P2P two-node infra)
