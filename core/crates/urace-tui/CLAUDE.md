# urace-tui

## Role
k9s-style TUI dashboard: sources, work queue, settlement, log panels, vitals.

## Entry points
- src/lib.rs — exports.
- src/app.rs — App state and main loop.
- src/ui.rs — ratatui render pass.
- src/event_handler.rs — crossterm input.
- src/command_dispatch.rs — command routing.
- src/vitals_collector.rs — telemetry collector.

## Local commands
cd core && cargo build -p urace-tui -j1
cd core && cargo test --lib -p urace-tui -j1

## Pitfalls
- ratatui 0.29 + crossterm 0.28; API changed between majors — do not mix old examples.
- TUI runs on a tokio runtime; blocking I/O in render path freezes the UI — use channels.
- Read-only surface; TUI must never mutate ledger or state directly, only read via urace-types.
