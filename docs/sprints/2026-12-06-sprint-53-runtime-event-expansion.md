# Sprint 53 — RuntimeEvent expansion + operational visibility

**Date:** 2026-12-06  
**Branch:** main

## Goal

Expand `RuntimeEvent` from 2 variants to 7, wire them from every critical path, and
render all variants in the TUI — eliminating operational blindness for authority
denials, task lifecycle, and settlement skips.

## Root cause

Sprint 50 wired `CycleCompleted` and `CreditMinted`. An operator running
`urace run --tui` has zero visibility into authority denials, queued/completed/failed
tasks, or skipped settlements. These are the most operationally important signals.

## New variants

| Variant | Fields | Emitted from |
|---------|--------|-------------|
| `AuthorityDenied` | `scope`, `title`, `gate`, `outcome` | `work_dispatch.rs` after `GovernanceGuard::check_path` returns `Err` |
| `TaskQueued` | `task_id`, `goal_id`, `capability` | `work_market.rs` on enqueue |
| `TaskCompleted` | `task_id`, `goal_id`, `score_delta` | `work_dispatch.rs` on `AcceptedResult` |
| `TaskFailed` | `task_id`, `goal_id`, `reason` | `work_dispatch.rs` on executor error |
| `SettlementSkipped` | `reason`, `cycle` | `settlement_trigger.rs` when authority denies or rail is `none` |

## Phases

### Phase A — Extend RuntimeEvent enum

`urace/src/runtime_loop/runtime_event.rs`: add 5 new variants with serde derives.

### Phase B — Wire emit points

- `work_dispatch.rs`: emit `AuthorityDenied` after governance check failure; emit
  `TaskQueued` before submitting to pool; emit `TaskCompleted`/`TaskFailed` after
  pool returns.
- `settlement_trigger.rs`: emit `SettlementSkipped` when settlement is bypassed.
- All use `let _ = ctx.event_bcast.send(...)` (lossy — same pattern as existing).

### Phase C — TUI rendering

`urace/src/main.rs` TUI event handler: match all 7 variants, prepend formatted log
lines. Use distinct prefixes: `[AUTH DENIED]`, `[TASK]`, `[SETTLE SKIP]`, etc.

## Falsifiable success criterion

```sh
urace run --tui
# operator sees [AUTH DENIED], [TASK queued/completed/failed], [SETTLE SKIP]
# in real time as work flows through the runtime
cargo test -p urace -- runtime_event
# new unit tests pass for each emit point
```

## Status

- [ ] Phase A: 5 new RuntimeEvent variants
- [ ] Phase B: emit points wired
- [ ] Phase C: TUI renders all variants
- [ ] `cargo test` clean
