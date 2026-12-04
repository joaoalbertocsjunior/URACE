# URACE Sprint 6 — Live OpenHands Integration

**Sprint start:** 2026-12-04
**Primary objective:** Wire `OpenHandsAdapter` into the runtime loop so that when `config.executor.openhands_base_url` is set, work tasks are dispatched via `BoundedWorkRequest` → `OpenHandsAdapter` → `EvidenceRecord` → `AcceptedStateStore::accept_candidate()`. Fully hermetic via the existing mock server — no live OpenHands required.
**Deferred:** External-service infrastructure (Temporal, Cedar/OPA, SPIFFE/SPIRE, Sigstore).

---

## Context: What Sprints 1–5 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11 governance kernel; 9 DoD criteria |
| Sprint 2 | Hermetic execution loop; MockOpenHandsServer; e2e_execution_loop tests |
| Sprint 3 | AcceptedStateStore; HeuristicQualityScorer; PeerReconciliationGateway |
| Sprint 4 | AcceptanceRewardEngine; UCR mint end-to-end |
| Sprint 5 | All 4 components wired into LoopContext |

**What is still missing:**
1. `RuntimeConfig.executor` has no `openhands_base_url` field — there is no way to point the loop at a real OpenHands server.
2. `dispatch_work()` always routes through `ExecutorPool` (sandbox backend) — `OpenHandsAdapter` is never called from the loop.
3. No loop-level test drives a full `BoundedWorkRequest` → `OpenHandsAdapter` → evidence → acceptance cycle.

**Existing assets to reuse (do NOT reimplement):**
- `urace_executor::OpenHandsAdapter` + `OpenHandsConfig` — full HTTP client, Sprint 2.
- `urace_executor::mock_openhands_server::{MockOpenHandsServer, MockScenario}` — in-process axum server, Sprint 2.
- `urace_types::{BoundedWorkRequest, BoundedWorkRequestBuilder, ExecutorAdapter}` — the trait and request type.
- `core/crates/urace/tests/e2e_execution_loop.rs` — 4 existing tests proving the adapter works; read them for patterns before writing new tests.

---

## Phase 1: Extend `RuntimeConfig` with `openhands_base_url`

### 1.1 — Read first

- `crates/urace/src/config.rs` — `ExecutorConfig` struct (line ~284); `RuntimeConfig` struct
- `crates/urace-executor/src/openhands_adapter.rs` — `OpenHandsConfig` fields (`base_url`, `api_key_env_var`, `poll_interval_ms`, `max_polls`)

### 1.2 — Add field to `ExecutorConfig`

In `crates/urace/src/config.rs`, add to `ExecutorConfig`:

```rust
/// Base URL for a live OpenHands server (e.g. "http://localhost:3000").
/// When `None`, the sandbox ExecutorPool handles all work locally.
/// When `Some(url)`, tasks are dispatched via OpenHandsAdapter instead.
#[serde(default)]
pub openhands_base_url: Option<String>,
```

`Default::default()` → `None` (no change to existing behavior).

No other changes to `config.rs` needed.

---

## Phase 2: Wire `OpenHandsAdapter` into `LoopContext`

### 2.1 — Read first

- `crates/urace/src/runtime_loop.rs` — `LoopContext` struct, `LoopContext::new()`, `dispatch_work()`
- `crates/urace-executor/src/openhands_adapter.rs` — `OpenHandsAdapter::new(config: OpenHandsConfig)`, `fn execute(request: BoundedWorkRequest) -> Result<ExecutionResult, ExecutorAdapterError>`
- `crates/urace-types/src/lib.rs` — `ExecutorAdapter` trait, `BoundedWorkRequest`, `BoundedWorkRequestBuilder`
- `crates/urace/tests/e2e_execution_loop.rs` — how `BoundedWorkRequest` is built from a work task

### 2.2 — Add optional field to `LoopContext`

Add to `LoopContext` struct:

```rust
/// OpenHands executor adapter — `Some` when `config.executor.openhands_base_url` is set.
pub openhands_adapter: Option<Arc<OpenHandsAdapter>>,
```

In `LoopContext::new()`, after `executor_pool` is built, add:

```rust
let openhands_adapter = ctx_config.executor.openhands_base_url.as_deref().map(|url| {
    let oh_cfg = OpenHandsConfig {
        base_url: url.to_string(),
        ..OpenHandsConfig::default()
    };
    info!(url, "OpenHandsAdapter wired");
    Arc::new(OpenHandsAdapter::new(oh_cfg))
});
```

Where `ctx_config` is the `config` parameter. Adapt variable names to match the actual `LoopContext::new()` signature — the config is the first param and is moved into `LoopContext::config`. Read the code to see how `config` is referenced before the return.

Add `openhands_adapter` to the `Ok(LoopContext { ... })` return block.

Add imports:
```rust
use urace_executor::{OpenHandsAdapter, OpenHandsConfig};
```

### 2.3 — Route through `OpenHandsAdapter` in `dispatch_work()`

In `dispatch_work()`, in the **local execution path** (the path that currently calls `executor_pool.submit(request)`), add an early-return branch:

If `ctx.openhands_adapter` is `Some(adapter)`:

```rust
if let Some(ref adapter) = ctx.openhands_adapter {
    // Build a BoundedWorkRequest from the work task.
    use urace_types::BoundedWorkRequestBuilder;
    use secrecy::SecretString;
    use rust_decimal::Decimal;

    let req = BoundedWorkRequestBuilder::new(
        &task.task_id,
        SecretString::new("".to_string().into()),  // no auth token in daemon context
        Decimal::new(100, 0),                      // $100 budget ceiling
        120,                                       // 120 s timeout
        "",                                        // baseline_commit_hash — empty for now
        &code,
    ).build();

    let exec_start = std::time::Instant::now();
    match adapter.execute(req).await {
        Ok(result) => {
            let duration_ms = exec_start.elapsed().as_millis() as f64;
            // Score the result quality.
            let quality_input = QualityScoringInput {
                work_id: task.task_id.clone(),
                diff: result.diff.clone().unwrap_or_default(),
                test_output: result.output.clone().unwrap_or_default(),
                tokens_used: result.tokens_used,
                wall_seconds: (duration_ms / 1000.0) as u64,
                baseline_score: 0.0,
            };
            let quality_score = ctx.quality_scorer.score(&quality_input).unwrap_or(0.0);

            // Attempt acceptance when quality gate passes.
            if result.success && quality_score >= 0.5 {
                if let Ok(cid) = ctx.accepted_state.register_candidate(
                    task.task_id.clone(),
                    vec![format!("openhands-{}", task.task_id)],
                ) {
                    debug!(cid = %cid, quality_score, "OpenHands candidate registered; acceptance requires peer evidence");
                }
            }

            // Cost accounting.
            ctx.cost_ledger.record_call_with_baseline(
                "openhands", "claude-sonnet-4-6", &task.task_id, "daemon",
                result.tokens_used, 0, 0, 0, 0.0, direct_usd,
            );

            // Advance goal if applicable.
            if result.success {
                let collect_span = tracing::info_span!("urace.lifecycle.collect",
                    "urace.lifecycle_id" = tracing::field::Empty,
                    "urace.intent_id"    = tracing::field::Empty,
                    "urace.operation_id" = tracing::field::Empty,
                    "urace.executor_id"  = tracing::field::Empty,
                    "urace.state_id"     = tracing::field::Empty,
                );
                advance_goal_from_task(ctx, &task.task_id, true)
                    .instrument(collect_span)
                    .await;
            }
            debug!(task_id = %task.task_id, duration_ms, quality_score, "task executed via OpenHands");
        }
        Err(e) => {
            warn!(error = %e, task_id = %task.task_id, "OpenHands execution failed; not falling back to local");
        }
    }
    ctx.work_market.complete_job();
    continue;
}
```

**IMPORTANT before writing**: Read the actual `ExecutionResult` struct fields returned by `OpenHandsAdapter::execute()` — specifically whether it has `diff`, `tokens_used`, `output`, `success`. Use grep:
```sh
grep -n "pub struct ExecutionResult\|pub diff\|pub tokens_used\|pub output\|pub success" crates/urace-executor/src/lib.rs crates/urace-types/src/lib.rs
```
Adapt field names accordingly. If `diff` doesn't exist, skip it. If `tokens_used` doesn't exist on `ExecutionResult`, use `0u64`.

Also check whether `OpenHandsAdapter::execute()` is `async` or sync. If async, the `await` is correct. If sync, remove it.

---

## Phase 3: Loop integration tests with MockOpenHandsServer

New file: `crates/urace/tests/openhands_loop.rs`

**Setup pattern** (read `e2e_execution_loop.rs` for exact server startup — reuse that exact pattern):
```rust
let server = MockOpenHandsServer::start(MockScenario {
    tokens_used: 50_000,
    never_finish: false,
}).await;
let url = server.base_url();
```

Write 4 tests:

1. `openhands_loop_happy_path`
   - Create `RuntimeConfig` with `executor.openhands_base_url = Some(mock_url)`.
   - Create `LoopContext` — verify `ctx.openhands_adapter.is_some()`.
   - Add a goal-linked task to the work market.
   - Run `run_one_cycle()`.
   - Assert cycle completes without panic; `ctx.cost_ledger.records()` is non-empty.

2. `openhands_loop_no_url_uses_local_pool`
   - Create `RuntimeConfig` with default (no `openhands_base_url`).
   - Create `LoopContext` — verify `ctx.openhands_adapter.is_none()`.
   - Run `run_one_cycle()` with a source — assert `outcome == "sources_polled"`.

3. `openhands_loop_candidate_registered_on_success`
   - Create `LoopContext` with mock URL.
   - Post a work task directly to `ctx.work_market`.
   - Run `run_one_cycle()`.
   - `ctx.accepted_state.snapshot().pending_candidates` may be non-empty (candidate registered) — assert no panic, state accessible.

4. `openhands_loop_governance_still_blocked`
   - Create `LoopContext` with mock URL.
   - Run 3 cycles.
   - Assert `GovernanceGuard::check_path("intent", None, now, None).is_err()` — OpenHands execution does not grant authority.

**Important**: `MockOpenHandsServer` is gated by `cfg(any(test, feature = "test-utils"))` and `openhands` feature on `urace-executor`. Verify `urace/Cargo.toml` dev-deps has `urace-executor = { path = "../urace-executor", features = ["openhands", "test-utils"] }` (it should — Sprint 2 added this). Also add `urace-authority` to dev-deps if `GovernanceGuard` is not reachable.

Add `run_one_cycle` to the public API if needed — check whether it's `pub async fn` or `pub(crate) async fn` in `runtime_loop.rs`. It was called from existing loop tests via `super::*`, so it should be accessible within the crate. For integration tests, it may need to be `pub` — check and patch if needed.

---

## Phase 4: DoD regression pass

```sh
cd core
cargo test -p urace 2>&1 | grep -E "^running|^test result|FAILED"
cargo test --test dod 2>&1 | tail -15
cargo test --test ucr_economy 2>&1 | tail -8
cargo test --test e2e_execution_loop 2>&1 | tail -8
cargo test -p urace-benchmarking 2>&1 | grep "^test result"
cargo build 2>&1 | tail -3
```

All must pass. Fix any regression. Do not add `#[ignore]`.

---

## Definition of Done — Sprint 6

Sprint 6 is complete when **all** of the following pass:

1. `RuntimeConfig.executor.openhands_base_url: Option<String>` exists and deserializes from YAML config.
2. `LoopContext.openhands_adapter: Option<Arc<OpenHandsAdapter>>` is `Some` when URL is configured, `None` otherwise.
3. `dispatch_work()` routes through `OpenHandsAdapter` when adapter is `Some`, scores result via `quality_scorer`, registers candidate in `accepted_state`.
4. `cargo test --test openhands_loop` — 4 tests pass.
5. `cargo test --test dod` — all 10 DoD tests still pass.
6. `cargo test --test e2e_execution_loop` — all 4 Sprint 2 tests still pass (no regression).
7. `cargo build` — zero errors.

---

## Deferred to Sprint 7

| Item | Reason |
|---|---|
| Live OpenHands server test | Requires `openhands` binary installed locally |
| Temporal lifecycle durability | No live Temporal server |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Multi-peer live network test | Requires ≥ 2 nodes |
| Sigstore live bundle verification | Requires Rekor transparency log |
