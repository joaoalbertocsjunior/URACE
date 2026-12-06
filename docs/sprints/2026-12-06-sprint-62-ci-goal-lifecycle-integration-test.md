# Sprint 62 — CI integration test: full goal lifecycle with mocked API

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

A single `cargo test` command runs one full goal lifecycle — goal creation → planning → work dispatch → quality scoring → UCR mint — with the Claude API call mocked at the HTTP boundary. This test runs in CI without any real API key.

## Background

The runtime loop cycle in `core/crates/urace/src/runtime_loop/cycle.rs` calls `ctx.planner.maybe_plan_with_intent(...)`. `ClaudeAutoPlanner` in `core/crates/urace-work/src/planner.rs` makes a `reqwest` blocking call. No test-double for this HTTP call exists in the codebase.

`OpenHandsAdapter` has a `mock_openhands_server` module in `core/crates/urace-executor/src/mock_openhands_server.rs` gated by `cfg(any(test, feature = "test-utils"))`. A similar pattern can be used for the planner.

The `LoopContext` in `core/crates/urace/src/runtime_loop/mod.rs:139` holds `planner: Arc<AnyPlanner>`. `AnyPlanner` has no trait abstraction — it directly contains `ClaudeAutoPlanner` and `CodexPlanner`. To mock the HTTP call, the simplest path is an `axum` stub server started in the test.

`CreditLedger` in `core/crates/urace-ledger/src/credit_ledger.rs` can be opened in-memory (`CreditLedger::in_memory()`), making it safe to assert mint in tests.

## Gap

1. No end-to-end test file covering plan → dispatch → quality → mint.
2. No HTTP stub for the Anthropic API (`/v1/messages`).
3. `AnyPlanner` has no seam for injecting a base URL in tests.
4. The CI pipeline runs only unit tests; there is no labeled integration test suite.

## Changes required

### `core/crates/urace-work/src/planner.rs`

Add a `base_url: Option<String>` field to `ClaudeAutoPlanner`. When `Some`, use it as the API root instead of `https://api.anthropic.com`. Expose `ClaudeAutoPlanner::with_base_url(url: &str)` constructor used in tests.

### `core/crates/urace-work/tests/goal_lifecycle.rs` (new, feature `ci_integration_test`)

```
1. Start a minimal axum server on 127.0.0.1:0 that handles:
   - POST /v1/messages → returns { "content": [{"text": "[{\"id\":\"t1\",\"status\":\"ready\",\"dependencies\":[]}]"}] }
2. Build AnyPlanner::new_with_claude_url(port) using the test-only constructor.
3. Create a GoalStore in a tempdir.
4. Create a CreditLedger::in_memory().
5. Create one goal: id="ci-goal-1", scope="work_market", status=Active.
6. Create a WorkMarket, post task "goal-ci-goal-1".
7. Build a minimal ExecutorPool backed by NativeBootstrapExecutor.
8. Run dispatch_work equivalent: submit bid, select winner, execute, score result.
9. Assert quality_score >= 0.5.
10. Assert credit_ledger.balance("daemon") > 0 after mint.
```

### `core/crates/urace-work/Cargo.toml`

Add feature:
```toml
[features]
ci_integration_test = ["axum", "tokio/full"]
```

### `.github/workflows/ci.yml` (or equivalent CI config file)

Add a step:
```yaml
- name: Integration test (goal lifecycle)
  run: cargo test -p urace-work --features ci_integration_test -- goal_lifecycle
```

## Acceptance criteria

```sh
cargo test -p urace-work --features ci_integration_test -- goal_lifecycle
# passes: plan stub returns task, executor echoes result, mint fires

cargo test  # full workspace stays green
```

## Dependencies

Sprints 57–61 (planner wiring, quality threshold, re-queue, regression detection)
