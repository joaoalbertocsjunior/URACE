# Sprint 131 — Split `main.rs` into CLI modules

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Refactor `urace/src/main.rs` (1,986 lines) by extracting CLI handler functions into focused modules, reducing `main.rs` to ~400 lines containing only argument parsing and subcommand dispatch.

## Background

`main.rs` already has three sibling modules (`cli_governance.rs`, `cli_work.rs`, `cli_metrics.rs`) that follow the extraction pattern. The remaining inline handlers in `main.rs` break down into five natural groups by responsibility: runtime (`handle_version`, `handle_status`, `handle_run`, `handle_doctor`), setup (`handle_setup`, `handle_init`, `handle_config`), network (`handle_network`), settlement (`handle_settle`, `handle_settle_status`, `handle_balance`), and integration (`handle_source`, `handle_work`, `handle_telemetry`, `handle_tui`, `handle_web`, `handle_executor`).

## Changes required

Create five new files:

**`cli_runtime.rs`** — `handle_version`, `handle_status`, `handle_run`, `handle_doctor`

**`cli_setup.rs`** — `handle_setup`, `handle_init`, `handle_config`

**`cli_network.rs`** — `handle_network`

**`cli_settlement.rs`** — `handle_settle`, `handle_settle_status`, `handle_balance`

**`cli_integration.rs`** — `handle_source`, `handle_work`, `handle_telemetry`, `handle_tui`, `handle_web`, `handle_executor`

In `main.rs`, replace moved handler bodies with module declarations and the existing match dispatch unchanged. `main.rs` retains: imports, module declarations, `main()`, and the match statement.

## Acceptance criteria

```sh
wc -l core/crates/urace/src/main.rs         # expect ≤ 400
wc -l core/crates/urace/src/cli_runtime.rs  # expect ≥ 400
cargo test --workspace
urace --help
urace status && urace run --help && urace doctor --help
cargo clippy --workspace
```

## Why this is not a rabbit hole

`main.rs` at 1,986 lines mixes CLI parsing, subcommand dispatch, and business logic. Sprint 131 moves CLI handlers to `cli/` submodules — no behavior changes, but each module becomes independently testable and auditable. The pattern already exists in this codebase (`cli_governance.rs`, `cli_work.rs`); this sprint completes it.

## Dependencies

Requires CLI argument structs (from `cli.rs`) to remain unchanged and public. Requires `LoopContext` and runtime types to be accessible from new modules. No breaking changes to CLI interface.
