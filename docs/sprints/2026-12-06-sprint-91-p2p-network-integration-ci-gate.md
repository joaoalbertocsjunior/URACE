# Sprint 91 — P2P network integration CI gate

**Date:** 2026-12-06
**Status:** Planned

## Goal

All P2P integration tests run reliably in CI under 60 seconds. UDP ports are OS-assigned (`:0`), no fixed ports are assumed. Tests that require internet access are feature-gated and skipped by default.

## Background

The existing P2P tests in `urace-p2p/tests/` include `p2p_two_node.rs` (Sprint 47) and `real_p2p_savings.rs` (Sprint 55). Sprint 77 adds `two_node_full.rs`. Sprint 90 adds `tier2_e2e_smoke.rs`.

P2P tests that use real UDP sockets can be flaky if:
- Port conflicts occur between parallel test runs.
- Bootstrap timing is too aggressive (peer not yet visible).
- The 2-second wait for peer discovery is timing-dependent.

The `real_p2p_test` feature from Sprint 55 gates tests that need live UDP. Similar gating is needed for all new two-node tests.

## Gap

1. No consistent feature flag naming for P2P integration tests.
2. No shared test helper for "wait until peer_count >= N" with a timeout.
3. No CI step that explicitly runs the P2P integration suite.
4. Bootstrap timing is a hardcoded `sleep` — fragile under load.

## Changes required

### `core/crates/urace-p2p/src/test_helpers.rs` (new, `cfg(test)`)

```rust
pub async fn wait_for_peer_count(service: &P2PService, min_count: usize, timeout_secs: u64)
    -> Result<(), &'static str>
{
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    loop {
        if service.status().peer_count >= min_count { return Ok(()); }
        if std::time::Instant::now() > deadline { return Err("timeout waiting for peers"); }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}
```

### All P2P two-node tests

Replace `tokio::time::sleep(Duration::from_secs(2))` with `wait_for_peer_count(&service, 1, 10)`.

### `core/crates/urace-p2p/Cargo.toml`

Consolidate feature flags:
```toml
[features]
p2p_integration_test = []
full_p2p_test = ["p2p_integration_test"]
real_p2p_test = ["p2p_integration_test"]
```

### CI workflow (`.github/workflows/ci.yml` or equivalent)

Add step:
```yaml
- name: P2P integration tests
  run: cargo test -p urace-p2p --features p2p_integration_test -- --test-threads=1
  timeout-minutes: 5
```

`--test-threads=1` prevents port conflicts between parallel P2P tests.

### All P2P integration test files

Add `#[timeout(30_000)]` (or manual timeout guard) to prevent test hangs blocking CI.

## Acceptance criteria

```sh
cargo test -p urace-p2p --features p2p_integration_test -- --test-threads=1
# all P2P integration tests pass in < 60s

cargo test  # workspace green
```

## Dependencies

Sprint 77 (two-node full test), Sprint 90 (Tier 2 E2E)
