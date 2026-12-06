# Sprint 87 — P2P NAT traversal: STUN probe on startup

**Date:** 2026-12-06
**Status:** Planned

## Goal

On startup with P2P enabled, the daemon probes a STUN server to discover its external IP and port, logs the result, and uses the discovered address in its `Pong` responses. Operators behind NAT can be discovered by peers without manual address configuration.

## Background

`urace-net` crate contains `stun.rs` and `ddns.rs` (from glob). `stun.rs` likely contains STUN probe logic.

`P2PServiceConfig` has `advertise: bool` (p2p_service.rs:56). When `advertise = true`, the node should advertise its external address.

`NodeContact` in `transport.rs` holds the peer's address. Currently addresses are `127.0.0.1` in tests; for internet nodes, the external IP is needed.

CLAUDE.md mentions `NetworkMode::Internet` as the `optimized()` default. Without STUN, an internet-mode node cannot determine its external address automatically.

## Gap

1. No STUN probe on `start_async`.
2. External IP is never stored or advertised in `Pong` messages.
3. `urace doctor` does not check reachability from the internet.
4. No configuration for STUN server URL.

## Changes required

### `core/crates/urace-net/src/stun.rs`

Read the file. If it is a stub, implement `probe_external_addr(stun_server: &str) -> Result<SocketAddr, StunError>` using a minimal STUN binding request over UDP.

Use the Google public STUN server `stun.l.google.com:19302` as default.

### `core/crates/urace/src/config.rs`

Add to `NetworkConfig`:
```rust
/// STUN server address for external IP discovery.
/// Default: "stun.l.google.com:19302"
#[serde(default = "default_stun_server")]
pub stun_server: String,
```

### `core/crates/urace-p2p/src/p2p_service.rs` — `start_async`

After binding the UDP socket, if `config.advertise`:
```rust
let external_addr = urace_net::stun::probe_external_addr(&config.stun_server)
    .unwrap_or_else(|_| local_addr);
info!(external_addr = %external_addr, "STUN: external address discovered");
self.external_addr = Some(external_addr);
```

Include `external_addr` in `Pong` messages.

### `core/crates/urace/src/main.rs` — `handle_doctor`

Add a network section:
```
Network:
  Mode:          internet
  Port:          7301
  External IP:   203.0.113.42:7301  [STUN]  ← or: unknown (STUN probe failed)
  Peers:         3
```

### `core/crates/urace-net/tests/stun_probe.rs` (new, feature `live_stun_test`)

```
#[cfg(feature = "live_stun_test")]
#[test]
fn stun_probe_returns_addr() {
    let addr = urace_net::stun::probe_external_addr("stun.l.google.com:19302")
        .expect("STUN probe should return an address");
    assert!(addr.port() > 0);
}
```

## Acceptance criteria

```sh
# Live test (requires internet):
cargo test -p urace-net --features live_stun_test -- stun_probe_returns_addr

# Doctor shows network section:
urace doctor
# → "External IP: X.X.X.X:7301 [STUN]" or "unknown (STUN probe failed)"

cargo test  # workspace green (live test skipped in CI by default)
```

## Dependencies

Sprint 80 (network CLI), Sprint 47 (P2P two-node infra)
