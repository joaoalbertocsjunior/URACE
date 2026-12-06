# Sprint 68 — Local executor seccomp assert on Linux

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

When the local executor pool submits a task on Linux, `assert_sandbox_active` is called and either the seccomp filter is confirmed active or the task is rejected. Non-Linux builds skip gracefully. A unit test verifies the assert path.

## Background

`assert_sandbox_active` is exported from `core/crates/urace-executor/src/seccomp.rs`. It was added per CLAUDE.md gap "Non-Linux sandbox silent skip": `assert_sandbox_active(result, require_seccomp)` — use `require_seccomp: cfg!(target_os = "linux")`.

In `core/crates/urace/src/runtime_loop/work_dispatch.rs`, the local execution path at line 748:
```rust
let exec_result = {
    match ctx.executor_pool.lock() {
        Ok(pool) => pool.submit(request),
        ...
    }
};
```
`ExecutorPool::submit` calls `NativeBootstrapExecutor::submit` (or whichever adapter). There is no `assert_sandbox_active` call before or after `pool.submit`.

`ExecutorPool` in `core/crates/urace-executor/src/lib.rs` wraps adapters via `ExecutorPoolAdapter` in `pool_adapter.rs`. The seccomp install hook is in `seccomp.rs:install_seccomp_filter`.

## Gap

1. `assert_sandbox_active` is not called in the dispatch path.
2. On Linux, a task can run without a seccomp filter silently.
3. No test covers the assert path for the dispatch loop.
4. `ExecutorPoolAdapter::submit` does not gate on sandbox state.

## Changes required

### `core/crates/urace-executor/src/pool_adapter.rs`

In `ExecutorPoolAdapter::submit`, before delegating to the inner adapter:
```rust
#[cfg(target_os = "linux")]
{
    use crate::seccomp::{assert_sandbox_active, SeccompAction};
    let sandbox_result = install_seccomp_filter(SeccompAction::Errno(1));
    if let Err(e) = assert_sandbox_active(sandbox_result, true) {
        return Err(ExecutorAdapterError::Other(format!("sandbox assert failed: {e}")));
    }
}
```

Add a `fn assert_sandbox_active_or_skip(result: Result<(), impl Error>, require: bool) -> Result<(), String>` helper that returns `Ok(())` on non-Linux.

### `core/crates/urace-executor/src/seccomp.rs`

Verify (read) `assert_sandbox_active` signature — it currently panics. Change to return `Result<(), String>` to avoid panic in production paths. Add a `assert_dangerous_blocked` test helper variant.

### `core/crates/urace-executor/tests/seccomp_assert.rs` (new, `cfg(target_os = "linux")`)

```rust
#[test]
#[cfg(target_os = "linux")]
fn seccomp_assert_active_after_install() {
    use urace_executor::seccomp::{install_seccomp_filter, SeccompAction};
    let result = install_seccomp_filter(SeccompAction::Errno(1));
    // After install, assert_sandbox_active should not error.
    urace_executor::seccomp::assert_sandbox_active(result, true)
        .expect("seccomp should be active after install");
}
```

## Acceptance criteria

```sh
# Linux only:
cargo test -p urace-executor -- seccomp_assert_active_after_install

# Non-Linux: test is skipped, no failures
cargo test -p urace-executor

# Dispatch test: pool.submit returns Err if seccomp fails (mock)
cargo test -p urace-executor -- pool_submit_rejects_without_sandbox

cargo test  # workspace green
```

## Dependencies

Sprint 56 (executor first-run path)
