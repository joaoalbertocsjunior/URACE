# Sprint 126 — Two-node loopback discovery test

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Create a reproducible integration test that verifies DHT peer discovery works between two local nodes without external dependencies.

## Background

The existing two-node tests (`urace-p2p/tests/two_node_full.rs`, `borrow_deliver.rs`) use real UDP sockets on localhost. This new test focuses specifically on the DHT discovery path: Node A boots with no bootstrap peers, Node B bootstraps from Node A's auto-assigned address, and Node B's routing table must contain Node A's peer ID within 2 seconds. A second `#[ignore]` test covers connectivity to a real external node when `URACE_LIVE_PEER` is set.

## Changes required

### `urace-p2p/tests/live_discovery.rs` (new file)

Test `test_two_node_loopback_discovery`:
1. Start `P2PServiceConfig { port: 0, bootstrap_peers: vec![], advertise: false, ... }` as Node A.
2. Read Node A's bound address via `svc_a.transport.as_ref().expect().local_addr()`.
3. Start Node B with `bootstrap_peers: vec![format!("{}@{}", peer_id_a, addr_a)]`.
4. Poll `svc_b.async_routing_table.read().await` every 100ms for up to 2 seconds; assert Node A's `peer_id` appears in a bucket.

Test `test_two_node_live_external` (`#[ignore]`, reads `URACE_LIVE_PEER` env var): start a single node, poll routing table for any entry within 5 seconds.

### `.github/workflows/release-gate.yml`

```yaml
- name: Two-node loopback discovery
  run: cargo test -p urace-p2p --test live_discovery -- two_node_loopback_discovery --test-threads=1
```

## Acceptance criteria

```sh
cargo test -p urace-p2p --test live_discovery -- two_node_loopback_discovery
cargo build --tests -p urace-p2p
URACE_LIVE_PEER="node1@1.2.3.4:7301" \
    cargo test -p urace-p2p --test live_discovery -- --ignored two_node_live_external
```

## What this closes

G85 (closed). All P2P integration tests use in-process mocks; no test sends real UDP datagrams between two DHT nodes. Without this test, a regression in the Kademlia bootstrap ping or routing table insertion path would not surface in CI. This is the smallest test that proves real-socket P2P discovery works end to end.

## Dependencies

Requires `P2PService`, `async_routing_table`, and `transport.local_addr()` to be public (already are). Requires tokio `#[tokio::test]`.
