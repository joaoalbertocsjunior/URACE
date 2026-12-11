# Sprint 122 — DNS seed nodes for automatic bootstrap peer discovery

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Enable automatic bootstrap peer discovery via DNS TXT record lookup so operators can run a URACE network without hardcoding peer addresses in every node's config.

## Background

Bootstrap peers are discovered via `URACE_BOOTSTRAP_PEERS` env var, `config.network.bootstrap_peers` from YAML, or a hardcoded fallback. When all bootstrap peers go offline, a node has no way to rejoin the network automatically. The standard pattern used by Bitcoin and other P2P networks is a DNS TXT record fallback: query `_urace-peers.urace.dev` for peer addresses. This sprint implements that fallback as the lowest-priority resolution step.

## Changes required

### `urace/src/config.rs`

Add `pub fn resolve_bootstrap_peers(config_peers: &[String]) -> Vec<String>` with priority order: (1) `URACE_BOOTSTRAP_PEERS` env var, (2) config file peers, (3) DNS TXT lookup for `_urace-peers.urace.dev` via `dig +short TXT` subprocess with 2s timeout. Return empty vec on DNS failure — standalone mode is acceptable.

Add private helper `fn resolve_dns_seed_peers(domain: &str) -> Result<Vec<String>>` that shells out to `dig`, parses TXT records of the form `peer_id@host:port`, and logs success/failure at `info!`/`debug!`.

In `RuntimeConfig::optimized()` and in `LoopContext::new()` (before `P2PServiceConfig` is constructed), replace the inline env-var read with `resolve_bootstrap_peers(&config.network.bootstrap_peers)`.

Add `info!` log when DNS seed is used: `"bootstrap peers resolved via DNS seed"`.

## Acceptance criteria

```sh
cargo build -p urace
cargo test -p urace -- resolve_bootstrap_peers
# env var override wins
export URACE_BOOTSTRAP_PEERS="peer1@1.2.3.4:7301"
cargo test -p urace -- resolve_bootstrap_peers_env_wins
# DNS fallback when no env var
unset URACE_BOOTSTRAP_PEERS
urace run --dry-run 2>&1 | grep -E "DNS seed|bootstrap"
```

## What this closes

G81 (closed). Bootstrap peers default to empty; there is no DNS TXT fallback; a node with no configured peers and no env var has no path back to the network after a restart. This sprint makes network re-entry automatic for operators who set a DNS record, without breaking any existing configuration path.

## Dependencies

Requires `dig` on the host (or add `trust-dns-resolver` crate). DNS TXT record operator setup is documented in Sprint 123. No breaking changes to existing config or API.
