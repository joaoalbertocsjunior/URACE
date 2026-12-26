# urace

## Role
Top-level binary crate: boots the runtime loop, CLI subcommands, telemetry, and authority-gated source/settlement adapters.

## Entry points
- src/main.rs — binary entrypoint, dispatches to CLI or runtime loop
- src/lib.rs — re-exports and library-facing API for tests
- src/bootstrap.rs — genesis/bootstrap wiring
- src/runtime_loop.rs or src/commands/ — subcommand handlers (audit, exchange, governance, product, work, settlement, network)
- src/source_boundary.rs, src/source_adapter.rs — authority-gated external input boundary
- src/settlement_sink_adapter.rs — settlement egress sink

## Local commands
cd core && cargo build -p urace -j1
cd core && cargo test --lib -p urace -j1

## Owned invariants
None owned here directly; this crate is the composition root. Every runtime path must go through `urace-authority::resolve()` / `resolve_with_budget()` — never bypass the GovernanceGuard.

## Pitfalls
- Entry point is `runtime_loop.rs`; `bootstrap.rs` only wires dependencies.
- State files (`state/state.json`, `exchange/config.json`, `exchange/audit.json`) are gitignored — never commit.
- Reserved phrases `override authority`, `bypass authority`, `ignore authority` are rejected at `bypass_guard.rs`; do not add alternate spellings as "fix".
- CLI subcommand modules are flat (`cli_*.rs`); keep new subcommands in that naming scheme.
