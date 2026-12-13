# Sprint 198 — DNS Seed Live Validation Test

**Date:** 2026-12-13
**Cycle:** 20 — Real Network Genesis
**Closes:** G148

---

## Problem

`resolve_bootstrap_peers()` has DNS TXT fallback logic (Sprint 122) but it has never been tested against a real live TXT record. The DNS seed path could have a silently broken parser, wrong TXT key format, or timeout that only manifests against real DNS infrastructure.

## What to build

### 1. `urace-p2p/tests/dns_seed_live.rs`

```rust
#[test]
#[ignore] // requires URACE_DNS_SEED env var pointing to live TXT record
fn dns_seed_resolves_to_live_bootstrap_peer() {
    let domain = std::env::var("URACE_DNS_SEED")
        .expect("URACE_DNS_SEED must be set");
    let peers = resolve_bootstrap_peers_from_dns(&domain)
        .expect("DNS resolution failed");
    assert!(!peers.is_empty(), "DNS TXT returned no peers for {domain}");

    // Attempt connection to first returned peer
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let svc = P2PService::new_minimal().await.unwrap();
        svc.connect_peer(&peers[0]).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            if svc.peer_count() >= 1 { break; }
            if tokio::time::Instant::now() > deadline {
                panic!("peer_count never reached 1 within 10s");
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
}
```

### 2. Advisory CI job in `release-gate.yml`

```yaml
dns-seed-live:
  name: DNS seed live validation
  runs-on: ubuntu-latest
  if: ${{ secrets.URACE_DNS_SEED != '' }}
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: >
        URACE_DNS_SEED=${{ secrets.URACE_DNS_SEED }}
        cargo test -p urace-p2p --test dns_seed_live -- --ignored dns_seed_resolves_to_live_bootstrap_peer
```

### 3. `resolve_bootstrap_peers_from_dns` exposed as `pub(crate)` for test use

Ensure the DNS resolution function is independently callable from the test without needing a full `P2PService` init. Add `pub(crate) fn resolve_bootstrap_peers_from_dns(domain: &str) -> Result<Vec<Multiaddr>>` if not already separated from the startup path.

## Proof

```sh
URACE_DNS_SEED=_urace-bootstrap.yourdomain.com \
  cargo test -p urace-p2p --test dns_seed_live -- --ignored
```

## Files

- `core/crates/urace-p2p/tests/dns_seed_live.rs` — new
- `core/crates/urace-p2p/src/bootstrap.rs` (or equivalent) — expose `resolve_bootstrap_peers_from_dns`
- `.github/workflows/release-gate.yml` — advisory job
- `CLAUDE.md` — G148 added
- `PROGRESS.md` — Sprint 198 Done
