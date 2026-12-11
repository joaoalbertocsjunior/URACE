# Sprint 155 — Live peer discovery UI during `urace run --p2p`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

When `urace run --p2p` starts with no peers yet, print a live counter "Discovering peers (N/3)..." that overwrites itself as peers connect. After N≥3 peers or 30 s, prints "Connected to N peer(s)" and starts the main loop. `urace run --p2p --no-wait` skips the wait and starts immediately.

## Background

`urace run --p2p` currently starts the runtime loop with or without peers silently. With the Cycle 9 P2P stack live, operators launching a new node see no feedback while the DHT bootstraps. For a tool aiming at a 15-minute onboarding target (Sprint 154), silent startup is a friction point.

`P2PService` maintains a connected peer table. A `peer_count()` method can be polled. The discovery wait loop belongs in `cli/run.rs` before `LoopContext::new()` starts the cycle. The `\r` trick (overwrite current line) avoids terminal spam.

## Changes required

### `core/crates/urace-p2p/src/p2p_service.rs`

Add:

```rust
pub fn peer_count(&self) -> usize {
    self.routing_table.read().len()
}
```

### `core/crates/urace/src/cli/run.rs` (or `main.rs`)

Add discovery wait before entering the main loop:

```rust
if p2p_enabled && !no_wait {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let n = p2p_service.lock().unwrap().peer_count();
        print!("\rDiscovering peers ({n}/3)...");
        stdout().flush().ok();
        if n >= 3 || Instant::now() >= deadline {
            let final_n = p2p_service.lock().unwrap().peer_count();
            println!("\rConnected to {final_n} peer(s)        ");
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
```

Add `--no-wait` flag to `RunArgs`.

## Acceptance criteria

```sh
cargo test -p urace -- run_p2p_prints_discovery_status
cargo test -p urace -- run_p2p_no_wait_starts_immediately
cargo test --workspace
```

`run_p2p_prints_discovery_status`: starts with 0 peers, asserts output contains "Discovering peers", then simulates 3 peers connecting, asserts "Connected to 3 peer(s)".
`run_p2p_no_wait_starts_immediately`: passes `--no-wait`, asserts discovery loop not entered.

## What this closes

Peer discovery happens automatically but invisibly. `urace status --network` (Sprint 124) shows peer count. It does not show which peers were discovered, their latency, or their capabilities. Operators who want to understand their network neighborhood have no tool. `urace network peers` makes discovery auditable.

## Dependencies

Sprints 121–127 (P2P service with peer table), Sprints 128–132 (`cli/run.rs` exists)
