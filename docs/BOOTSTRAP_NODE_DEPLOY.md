# Bootstrap Node Deployment

A URACE bootstrap node is a discovery-only P2P node that helps new installs find their first peers. It does not run an executor, settlement rail, or improvement loop — it only participates in the Kademlia DHT and gossip relay.

## Prerequisites

- A VPS reachable from the internet (Ubuntu 24.04 recommended; AWS, DigitalOcean, Hetzner all work)
- UDP port `9090` open inbound (or whichever port you choose)
- SSH key-based access (no password prompt)
- `dig` available on the host that runs `deploy_bootstrap_node.sh`

## Quick start

```sh
# From the URACE repo root:
./scripts/deploy_bootstrap_node.sh --host 203.0.113.5 --port 9090 --systemd
```

This builds the `urace` binary locally, copies it to the host, and installs a systemd service that restarts on failure.

### Options

| Flag | Default | Description |
|------|---------|-------------|
| `--host` | *(required)* | IP address or hostname of the VPS |
| `--port` | `9090` | UDP port for the bootstrap node to listen on |
| `--network` | `testnet` | Label only; does not affect node behavior |
| `--systemd` | off | Install as a persistent systemd service |
| `--user` | `root` | SSH user on the remote host |

### Pre-built binary

To skip the local build, set `URACE_BIN` to an existing binary path:

```sh
URACE_BIN=/path/to/urace ./scripts/deploy_bootstrap_node.sh --host 203.0.113.5
```

## Manual deployment

```sh
# On the VPS:
mkdir -p /opt/urace-bootstrap/state

# Copy the urace binary (or build on the VPS with cargo install)
scp target/release/urace root@203.0.113.5:/opt/urace-bootstrap/urace
chmod +x /opt/urace-bootstrap/urace

# Start the bootstrap node (foreground)
cd /opt/urace-bootstrap
./urace network bootstrap-node start --port 9090
```

The node prints its address and the DNS TXT record to publish:

```
Bootstrap node started
  addr : a3f1b2c4d5...@203.0.113.5:9090
  pid  : 12345

DNS TXT record to publish:
  _urace-peers.urace.dev IN TXT "a3f1b2c4d5...@203.0.113.5:9090"
```

## DNS TXT record

Publish the printed record at your DNS provider. The key must be exactly:

```
_urace-peers.urace.dev
```

This is the domain queried by `resolve_bootstrap_peers()` on every new URACE install that has no peers configured (`config.rs:734`).

Format of each TXT value:

```
peer_id@host:port
```

Multiple bootstrap nodes can be listed as separate TXT values on the same record.

## Checking status

```sh
# On the VPS:
./urace network bootstrap-node status
./urace network bootstrap-node addr

# If using systemd:
systemctl status urace-bootstrap
journalctl -u urace-bootstrap -f
```

## Firewall (UFW)

```sh
ufw allow 9090/udp comment "URACE bootstrap node"
ufw reload
```

## Peer_id stability

The node's peer_id is generated once on first start and persisted to `state/bootstrap_node.peer_id`. It is stable across restarts so that DNS TXT records do not need to be updated after a service restart.

## Security notes

- The bootstrap node runs with no executor, no settlement rail, and no access to any secrets.
- It does not store operator goals, work results, or UCR balances.
- Connections are admission-gated by the same `AdmissionGate` used in full nodes.
- Collateral staking is not enforced on bootstrap nodes (they serve as entry points, not market participants).
