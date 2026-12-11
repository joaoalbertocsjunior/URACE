# Bootstrap Node Setup

A URACE bootstrap node is a well-known, publicly reachable peer that new nodes
contact when they have no other known peers. It does not perform work or earn UCR
— its only role is to be a stable entry point for Kademlia peer discovery.

## System requirements

| Requirement | Minimum |
|-------------|---------|
| Public IP address | Static preferred; dynamic with DDNS acceptable |
| Open UDP port | 7301 (configurable) — must be reachable from the internet |
| RAM | 2 GB |
| Disk | 1 GB (logs and state) |
| OS | Linux x86_64 (Ubuntu 22.04+ recommended) |
| URACE binary | Built from source: `cd core && cargo build --release` |

## Quick start

```sh
# 1. Build the binary
cd core && cargo build --release
cp target/release/urace /usr/local/bin/urace

# 2. Choose a stable peer ID (e.g. SHA-256 of your public key)
PEER_ID=$(echo -n "my-node-identity" | sha256sum | awk '{print $1}')

# 3. Launch
bash scripts/bootstrap_node.sh --peer-id "$PEER_ID" --port 7301
```

For a dry run that validates arguments without starting:

```sh
bash scripts/bootstrap_node.sh --dry-run --peer-id "$PEER_ID" --port 7301
# → "Validation passed (dry run)"
```

## Health check

After the node is running, verify NAT type and connectivity:

```sh
urace status --network --json | jq '.nat_type'
# Expected: "FullCone" or "Open"
# "Symmetric" means direct inbound connections will fail — a relay is required
```

A bootstrap node should always report `Open` or `FullCone`. `Symmetric` or
`Unknown` indicates a firewall or cloud NAT is blocking inbound UDP.

## DNS TXT record

Publish your bootstrap node so other operators find it automatically.
Add a TXT record to `_urace-peers.urace.dev` (or your own seed domain):

```
_urace-peers.urace.dev.  300  IN  TXT  "<peer_id>@<public_ip>:<port>"
```

Multiple nodes: space-separate entries within one TXT record or add multiple
TXT records — the resolver merges all results.

Example (multiple nodes in one record):

```
_urace-peers.urace.dev.  300  IN  TXT  "abc123@1.2.3.4:7301 def456@5.6.7.8:7301"
```

Verify publication:

```sh
dig +short TXT _urace-peers.urace.dev
# → "abc123@1.2.3.4:7301 def456@5.6.7.8:7301"
```

## Running as a systemd service

Create `/etc/systemd/system/urace-bootstrap.service`:

```ini
[Unit]
Description=URACE bootstrap node
After=network-online.target
Wants=network-online.target

[Service]
User=urace
Environment=URACE_BOOTSTRAP_PEERS=
ExecStart=/usr/local/bin/urace run --p2p --port 7301 --peer-id <YOUR_PEER_ID> --advertise
Restart=on-failure
RestartSec=10
StandardOutput=journal
StandardError=journal

[Install]
WantedBy=multi-user.target
```

Enable and start:

```sh
systemctl daemon-reload
systemctl enable --now urace-bootstrap
journalctl -fu urace-bootstrap
```

## Connectivity smoke test (env-gated)

To verify a running bootstrap node is reachable:

```sh
export URACE_BOOTSTRAP_ADDR="<peer_id>@<host>:<port>"
cargo test -p urace --test bootstrap_smoke -- --ignored bootstrap_connectivity
```

The test sends a Kademlia PING and expects any response within 2 seconds.
It is skipped automatically when `URACE_BOOTSTRAP_ADDR` is not set.
