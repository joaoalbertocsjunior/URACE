# Sprint 71 — Tier 1 end-to-end smoke test: plan → execute → mint in one command

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

A single `cargo test` command runs the full Tier 1 loop — goal creation, real AI planning (mocked HTTP), local execution, quality scoring, UCR mint — and asserts the final state. This becomes the CI smoke gate for Tier 1 completion.

## Background

Sprints 57–70 wire all individual components:
- Sprint 62 adds `LoopContext::for_test` and a goal lifecycle test.
- Sprint 64 adds an OpenHands dispatch test.
- Sprint 70 adds `advance_goal_from_task` coverage.

No single test covers the **full** `run_one_cycle` path from an empty state through mint. `run_one_cycle` is the top-level function in `cycle.rs:18`; it calls `poll_sources`, `run_auto_plan`, `derive_work_from_goals`, `dispatch_work`, and `run_improvement_step` in sequence.

## Gap

A combined integration test that:
1. Starts with empty `GoalStore`, empty `WorkMarket`, and no sources.
2. Triggers one full `run_one_cycle`.
3. Asserts that at least one goal was seeded (cold-start), planned, dispatched, and completed.
4. Asserts `credit_ledger.balance("daemon") > 0`.

Does not exist. Sprints 62/64/70 each test sub-paths in isolation.

## Changes required

### `core/crates/urace/tests/tier1_e2e_smoke.rs` (new, `test-utils,openhands` features)

```
1. Create a tempdir.
2. Start stub HTTP servers:
   a. Anthropic API stub (/v1/messages → returns plan with one ready task).
   b. OpenHands stub (Sprint 56 start_stub_server).
3. Build LoopContext::for_test with:
   - planner → ClaudeAutoPlanner with stub URL (Sprint 57 with_base_url).
   - openhands_adapter → OpenHandsAdapter with stub URL.
   - auto_goals.enabled = true.
4. Assert ctx.goal_store.active_goals().len() >= 1 (cold-start seeds).
5. Call run_one_cycle(&ctx).await.
6. Assert at least one goal has status Completed in ctx.goal_store.
7. Assert ctx.credit_ledger.balance("daemon").unwrap_or(0) > 0.
8. Assert ctx.cost_ledger.records().len() >= 1.
9. Assert ctx.audit.entries() contains at least one MintTriggered event.
```

### `core/crates/urace/Cargo.toml`

Feature combination for this test:
```toml
[dev-dependencies]
axum = { ... }
```
Add `test-utils` to dev feature set.

### CI: add to workflow

```yaml
- name: Tier 1 E2E smoke test
  run: cargo test -p urace --features test-utils,openhands -- tier1_e2e_smoke
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils,openhands -- tier1_e2e_smoke
# passes: goal seeded, dispatched, completed, UCR minted

cargo test  # workspace green
```

This test becomes the falsifiable "Tier 1 complete" criterion. When it passes, Tier 1 is done.

## Dependencies

Sprints 57–70 (all Tier 1 components)
