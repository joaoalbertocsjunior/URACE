# urace-net

## Role
NAT traversal, STUN (RFC 5389), DDNS, tunnel management.

## Entry points
- src/lib.rs — exports.
- src/stun.rs — RFC 5389 STUN client.
- src/nat.rs — NAT type detection and traversal.
- src/ddns.rs — dynamic DNS client.
- src/tunnel.rs — tunnel management.

## Local commands
cd core && cargo build -p urace-net -j1
cd core && cargo test --lib -p urace-net -j1

## Pitfalls
- Feature `live_stun_test` gates tests that hit real STUN servers; default test run must not depend on it.
- Uses tokio + reqwest; keep DNS and STUN timeouts explicit — no default-blocking reads.
- STUN binding is best-effort; always have a fallback path, never assume success.
