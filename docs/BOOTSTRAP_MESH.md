# URACE Bootstrap Mesh — Multi-Region Setup (Sprint 212)

Three geographically distributed bootstrap nodes provide redundant peer discovery.
Each node runs `urace network bootstrap-node start --port 9090`.

## Recommended regions

| Region | Provider | Purpose |
|--------|----------|---------|
| us-east-1 | Any VPS | Primary Americas entry point |
| eu-west-1 | Any VPS | Europe entry point |
| ap-southeast-1 | Any VPS | Asia-Pacific entry point |

## DNS TXT records

Add all three to `_urace-peers.urace.dev`:

```
_urace-peers.urace.dev IN TXT "peer1@us-east.example.com:9090"
_urace-peers.urace.dev IN TXT "peer2@eu-west.example.com:9090"
_urace-peers.urace.dev IN TXT "peer3@ap-se.example.com:9090"
```

## Deploy

```sh
# Deploy to each node using the existing script:
URACE_BOOTSTRAP_HOST=your-vps-ip bash scripts/deploy_bootstrap_node.sh
```

Nodes gossip peer discovery automatically via Kademlia DHT.
A new install discovers all three via `resolve_bootstrap_peers_from_dns()`.
