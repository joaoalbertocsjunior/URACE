# Sprint 222 — Cycle 24 CI Gate

**Gap closed:** G168 — Cycle 24 not in CI release gate  
**Date:** 2026-12-13

## Changes
- `.github/workflows/release-gate.yml`: `market-browse-proof`, `stake-proof`, `mainnet-lightning-proof` (always-runs jobs); `cycle-24-gate` hard gate depending on all three + `cycle-25-gate`

## Gate commands
- `cargo test -p urace --lib -- market_browse`
- `cargo test -p urace --lib -- stake`
- `cargo test -p urace-settlement -- mainnet_lightning_health_check_returns_ready lightning_network`
