# urace-p2p

## Role
P2P network layer: BEP-5 Kademlia DHT, libp2p transport, gossip, peer admission, sybil collateral, cartel guard, delegation verification, relay incentives.

## Entry points
- src/lib.rs — module surface
- src/kademlia.rs, src/libp2p_transport.rs, src/mdns.rs, src/nat_traversal.rs — transport + discovery
- src/p2p_service.rs — top-level service wiring
- src/cartel_guard.rs, src/sybil_collateral*.rs (if present), src/peer_admission.rs — admission + abuse control
- src/relay_incentive.rs — relay-fee pathing (`RelayPath::hop_payouts()`)
- src/delegation_verifier.rs — FROST / delegation credential verification
- src/graph_monitor.rs (M09), src/network_health.rs (M66), src/reputation_diversity.rs (M34) — reputation + health enforcement

## Local commands
cd core && cargo build -p urace-p2p -j1
cd core && cargo test --lib -p urace-p2p -j1

## Owned invariants
- Multi-hop relay invariant: relay fee = 3%/N per hop; enforced via `RelayPath::hop_payouts()` in `relay_incentive.rs`. Single-hop node earns 3%; never allocate the full 3% to any one node in a multi-hop path.
- H14 scope-aware admission invariant: `SybilGate::check_and_record_with_cap(peer_addr, now, cap)` is the scope-aware admission entry point; callers pass `scope_policy::subnet_admission_window_cap(scope)` so Required (3) is strictly stricter than MetaOnly (10). Legacy `check_and_record` is a thin wrapper around the default cap.

## Pitfalls
- DelegationCredential and FROST APIs are versioned — breaking changes propagate to tests under `tests/`; keep adapter signatures stable.
- Gossip and DHT operations are async over tokio; do not block in message handlers.
- Transport choice (libp2p vs mdns) is feature-gated in some paths; check `Cargo.toml` features before conditional-compiling.
