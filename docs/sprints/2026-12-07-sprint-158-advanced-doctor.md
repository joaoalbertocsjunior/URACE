# Sprint 158 — Advanced `urace doctor` with network, settlement, and executor health checks

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace doctor` gains five new checks: DNS seed reachability, peer count vs required, settlement rail health (Lightning channel capacity / EVM RPC reachable), executor endpoint health, and required API key presence. Each check is timeout-bounded (3 s) and prints green/yellow/red with a fix hint.

## Background

Sprint 118 made `urace doctor` report 0 issues post-init for a correctly configured standalone node. That covered local configuration only. With Cycle 9 live P2P and Sprint 129 settlement wiring, network-layer health is now testable. Operators launching in production need actionable feedback before issues surface mid-cycle.

Each check is best-effort: a network timeout is yellow ("could not reach X in 3s"), not red. Only confirmed wrong configuration (missing key, channel capacity=0) is red. This follows the existing doctor output style.

## Changes required

### `core/crates/urace/src/main.rs` (or `cli/doctor.rs`)

Add five check functions, each `async fn check_*(ctx) -> DoctorResult` with a `timeout(Duration::from_secs(3), ...)` wrapper:

1. `check_dns_seed`: resolve the bootstrap DNS seed, report latency
2. `check_peer_count`: read `p2p_service.peer_count()`, warn if 0 and P2P enabled
3. `check_settlement_rail`: for Lightning, check `strike_client.channel_capacity_sats() > 0`; for EVM, HTTP GET `evm_rpc_url`
4. `check_executor_health`: HTTP GET `{executor_endpoint}/health`, expect 200
5. `check_api_keys`: check `ANTHROPIC_API_KEY` env var present; check `STRIKE_API_KEY` or `VOLTAGE_API_KEY` if Lightning rail configured

Each check appended to the existing doctor output table.

## Acceptance criteria

```sh
cargo test -p urace -- doctor_all_checks_complete_within_timeout
cargo test -p urace -- doctor_reports_missing_anthropic_key
cargo test --workspace
```

`doctor_all_checks_complete_within_timeout`: runs all 5 checks with mock network that sleeps 4 s, asserts total doctor runtime < 4 s (timeout fires, checks return yellow).
`doctor_reports_missing_anthropic_key`: runs check with `ANTHROPIC_API_KEY` unset in test env, asserts red result with fix hint referencing the env var name.

## What this closes

`urace doctor` checks local configuration and crypto setup. It does not check whether the P2P bootstrap node is reachable, whether the settlement rail is configured and reachable, or whether the network allows inbound connections. An operator with a misconfigured firewall or wrong bootstrap address gets no feedback until runtime failures occur. Advanced doctor catches these at setup time.

## Dependencies

Sprints 121–127 (P2P service), Sprints 133–140 (settlement rail wiring), Sprints 141–147, Sprint 118 (doctor baseline)
