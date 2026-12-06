# Sprint 96 — Operator dashboard summary: `urace status --full`

**Date:** 2026-12-06
**Status:** Planned

## Goal

`urace status --full` prints a human-readable summary covering all subsystems: goals, UCR balance, settlement, P2P peers, cost savings, and last cycle outcome. A non-expert operator can understand URACE's health from this single command.

## Background

`urace status` currently reads `LoopStatus` from `state.json` and prints basic fields. The `handle_status` function in `main.rs` formats JSON or a simple text output.

`LoopStatus` after Sprint 80 has `p2p_peer_count`. After Sprint 65 it shows `total_ucr_issued`. After Sprint 59 it shows budget consumption. The fields exist but are not assembled into a cohesive single-screen summary.

The `urace doctor` command (Sprint 56, extended in Sprints 65, 87, 94) covers health checks. `status --full` is the operational dashboard (not a health check — it shows current activity, not just warnings).

## Gap

1. No `--full` flag on `urace status`.
2. No assembly of all fields into a single readable summary.
3. `urace status` does not show active goal count, completed goal count, or the last 3 completed goals.
4. No progress bar or percentage display for cost savings.

## Changes required

### `core/crates/urace/src/cli.rs`

Add `--full` flag to `StatusArgs`:
```rust
#[arg(long)]
pub full: bool,
```

### `core/crates/urace/src/main.rs` — `handle_status`

When `args.full`:

Print a multi-section summary:

```
=== URACE Status ===
Runtime:
  Mode:          safe (Balanced autonomy)
  Cycle:         42 completed | last: 2026-12-06T14:32:01Z (12s ago)
  Outcome:       planned

Goals:
  Active:        2  | Pending: 1 | Completed: 15 | Cancelled: 0
  Last completed: starter-clear-pending-work (score: 0.78)

Economy:
  UCR balance:   1,250,000 UCR  (~$0.012500)
  P2P routed:    8 tasks saved ~$0.0034
  Settlement:    managed_lightning [connected]

Network (P2P):
  Peers:         3 | Port: 7301
  Features:      2 published | 5 borrows served

Cost:
  Total spent:   $0.0023 / $1.00 daily limit (0.23%)
  Savings:       47% average (8 P2P borrows)
```

### `core/crates/urace-web/src/state_reader.rs`

Verify `read_cost_totals()` returns `p2p_tasks_routed` and `p2p_total_saving_usd` (added in Sprint 55). These are needed for the savings line.

## Acceptance criteria

```sh
urace status --full
# → multi-section summary as above

urace status --full --json
# → JSON with all fields

cargo test -p urace -- status_full_output
cargo test  # workspace green
```

## Dependencies

Sprints 65, 80, 93 (UCR balance, network CLI, feature index)
