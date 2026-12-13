# Sprint 197 — Bootstrap Node Deploy + DNS TXT Record

**Date:** 2026-12-13
**Cycle:** 20 — Real Network Genesis
**Closes:** G147

---

## Problem

Zero external peers have ever connected to URACE. The P2P savings claim is architecturally complete and empirically void. Without a reachable bootstrap node, every new operator install starts with an empty DHT and no way to discover peers. `resolve_bootstrap_peers()` returns `[]` unless `URACE_BOOTSTRAP_PEERS` is manually set.

## What to build

### 1. `urace bootstrap-node` subcommand (`cli_network.rs`)

Add `BootstrapNode` variant to `NetworkSubcommand`:

```rust
BootstrapNode {
    #[clap(subcommand)]
    cmd: BootstrapNodeCmd,
}

enum BootstrapNodeCmd {
    Start { port: u16, network: NetworkKind },
    Status,
    Addr,
}
```

- `start` — launches a minimal P2P listener (no executor, no settlement, discovery + gossip relay only). Writes `state/bootstrap_node.pid` and `state/bootstrap_node.addr`. Registers as systemd service when `--systemd` flag provided.
- `status` — returns peer count, DHT table size, uptime from `state/bootstrap_node.addr`.
- `addr` — prints the full multiaddr for DNS TXT inclusion.

### 2. `scripts/deploy_bootstrap_node.sh`

Parameterized VPS deploy script:
```sh
./scripts/deploy_bootstrap_node.sh --host <IP> --port 9090 --network testnet
```

Steps:
1. `scp` the `urace` binary to the host
2. `ssh` to run `urace bootstrap-node start --port 9090 --systemd`
3. Echo the DNS TXT line: `_urace-bootstrap.yourdomain.com IN TXT "addr=<multiaddr>"`

### 3. `docs/BOOTSTRAP_NODE_DEPLOY.md`

Operator runbook: Ubuntu 24.04, AWS/DO/Hetzner, DNS TXT record, firewall rules (UDP 9090 open), monitoring with `urace bootstrap-node status`.

## Proof

```sh
# On machine B (no shared state with machine A):
URACE_BOOTSTRAP_PEERS=/ip4/<IP>/udp/9090/quic-v1/p2p/<PEER_ID> urace network peers
# → at least 1 peer listed
```

Unit test (no live infra required):
```sh
cargo test -p urace -- bootstrap_node_starts_and_accepts_peers
```

## Files

- `core/crates/urace/src/cli_network.rs` — `BootstrapNode` subcommand
- `core/crates/urace/src/cli.rs` — `NetworkSubcommand::BootstrapNode` variant
- `scripts/deploy_bootstrap_node.sh` — new
- `docs/BOOTSTRAP_NODE_DEPLOY.md` — new
- `CLAUDE.md` — G147 added to closed gaps
- `PROGRESS.md` — Sprint 197 Done

## CLAUDE.md entry

```
| G147: No production bootstrap node or DNS TXT record | `cli_network.rs` `scripts/deploy_bootstrap_node.sh` | `bootstrap-node start/status/addr` subcommand; deploy script; DNS TXT format documented (Sprint 197) |
```
