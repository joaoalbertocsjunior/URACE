# Sprint 219 — Capability Marketplace (`urace market browse`)

**Gap closed:** G165 — no peer capability discovery from CLI  
**Date:** 2026-12-13

## Changes
- `cli.rs`: `Market { cmd: MarketCommands }` + `MarketCommands::Browse` / `Price`
- `main.rs`: dispatch to `cli_work::handle_market()`
- `cli_work.rs`: `handle_market_browse()` reads `state/asset_registry.jsonl`, deduplicates by (peer_id, capability_tag), prints table; `handle_market_price()` queries `WorkMarket::market_clearing_price()`

## Tests
- `market_browse_returns_live_peers` — two registry entries → table row per unique peer/capability
- `market_browse_empty_state` — missing registry file → empty list, no panic
