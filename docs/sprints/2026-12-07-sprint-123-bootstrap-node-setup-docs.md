# Sprint 123 — Bootstrap node setup script and documentation

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Provide operators with a turnkey bootstrap node deployment package: shell script, documentation, and connectivity smoke test.

## Background

After Sprint 122 enables DNS seed lookup, operators need a way to bootstrap a new network or become a seed node. Without a documented path, the first operator who wants to join the network must read source code to understand requirements. This sprint closes that gap with three artifacts: a shell script, an operator doc, and an env-gated smoke test.

## Changes required

### `scripts/bootstrap_node.sh` (new, executable)

Script accepts `--port PORT`, `--peer-id ID`, `--dry-run`. Validates: `urace` in PATH, port in 1024–65535 range. Sets `URACE_BOOTSTRAP_PEERS=""` (bootstrap nodes must not bootstrap from peers), then `exec urace run --p2p --port "$PORT" --peer-id "$PEER_ID" --advertise`.

### `docs/BOOTSTRAP_NODE.md` (new)

Cover: system requirements (public IP, open port, 2 GB RAM), script usage and flags, health check (`urace status --network --json | jq '.nat_type'` → expect `"FullCone"` or `"Open"`), DNS TXT record format (`_urace-peers.urace.dev TXT "peer_id@host:port ..."`), and systemd unit file example for restart policy.

### `urace/tests/bootstrap_smoke.rs` (new, `#[ignore]`)

Env-gated test `test_bootstrap_connectivity`: reads `URACE_BOOTSTRAP_ADDR` as `peer_id@host:port`, sends a Kademlia PING via `UdpTransport`, expects any response within 2 seconds. Skips gracefully if env var absent.

### `.github/workflows/release-gate.yml`

Add optional step (runs only if `URACE_BOOTSTRAP_ADDR` secret is set): `cargo test -p urace -- --ignored bootstrap_connectivity`.

## Acceptance criteria

```sh
bash scripts/bootstrap_node.sh --dry-run --port 7301 --peer-id abc123
# expect: "Validation passed (dry run)"
bash scripts/bootstrap_node.sh --port 99999 --dry-run 2>&1 | grep -i "error.*port"
ls -l docs/BOOTSTRAP_NODE.md && wc -l docs/BOOTSTRAP_NODE.md  # ≥ 50 lines
cargo build --tests -p urace
```

## What this closes

G82 (closed). There is no runbook for setting up a discoverable bootstrap node, and there is no way to verify connectivity to one programmatically. Without this sprint, every operator who wants to join the network must read code and improvise. This sprint makes the first-node setup reproducible and testable.

## Dependencies

Requires Sprint 122 (DNS seed) for the DNS record format documented here. Requires `urace_p2p::transport::{UdpTransport, KademliaMessage}` to be public. DNS TXT record management is operator responsibility.
