# Executor Contract

All executor implementations must satisfy the `ExecutorAdapter` trait defined in
`core/crates/urace-types/src/executor_contract.rs`.

---

## `ExecutorAdapter` trait

```rust
pub trait ExecutorAdapter: Send + Sync {
    fn capabilities(&self) -> Vec<Capability>;

    fn submit(
        &self,
        request: BoundedWorkRequest,
    ) -> Result<ExecutionHandle, ExecutorAdapterError>;

    fn status(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<ExecutionStatus, ExecutorAdapterError>;

    fn collect(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<ExecutionResult, ExecutorAdapterError>;

    fn cancel(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<CancellationReceipt, ExecutorAdapterError>;
}
```

**Invariants enforced by the trait contract:**

- `submit()` MUST validate that `request.forbidden_paths` does not overlap with
  `request.allowed_paths` before dispatching.
- `collect()` MUST only return `Ok` when `status()` is `Completed`, `Failed`, or
  `TimedOut`.
- `cancel()` is idempotent — cancelling an already-terminal handle returns a receipt
  without error.

---

## `BoundedWorkRequest` fields

| Field | Type | Purpose |
|---|---|---|
| `request_id` | `RequestId` (uuid v7) | Idempotency key; time-ordered |
| `intent_ref` | `String` | Reference to the governing intent revision |
| `authority_token` | `SecretString` | §62z authority grant; never logged via Debug/Display |
| `allowed_paths` | `GlobSet` | Compiled glob patterns; empty = no path restriction |
| `forbidden_paths` | `GlobSet` | Compiled glob patterns; always enforced |
| `max_cost_usd` | `Decimal` | Hard budget ceiling; exact decimal, not f64 |
| `timeout_seconds` | `u64` | Wall-clock timeout; adapter must surface `Timeout` on breach |
| `baseline_state_id` | `String` | Commit hash of the baseline the executor should work from |
| `work_payload` | `String` | Opaque task description / prompt |

`authority_token` is wrapped in `secrecy::SecretString`. Its `Debug` impl prints
`[REDACTED]` to prevent accidental log exposure.

Glob path enforcement uses `globset::GlobSet` compiled at build time by
`BoundedWorkRequestBuilder`. An invalid pattern causes `build()` to return
`Err(ExecutorAdapterError::Internal)` before any dispatch occurs.

Budget arithmetic uses `rust_decimal::Decimal` throughout to avoid f64 rounding
errors in cost comparisons.

The idempotency key is a uuid v7 (`uuid::Uuid::now_v7()`), which is time-ordered
and can be used to deduplicate retried submissions.

---

## `BoundedWorkRequestBuilder` usage

```rust
use secrecy::SecretString;
use rust_decimal::Decimal;
use urace_types::BoundedWorkRequestBuilder;

let request = BoundedWorkRequestBuilder::new(
    "intent-rev-42",                              // intent_ref
    SecretString::new("grant-token".into()),      // authority_token
    Decimal::new(50, 2),                          // max_cost_usd = $0.50
    120,                                          // timeout_seconds
    "abc123def",                                  // baseline_state_id (commit hash)
    "Add property-based tests to parser module",  // work_payload
)
.allowed_patterns(vec!["src/**/*.rs".to_string()])
.forbidden_patterns(vec!["src/authority/**".to_string()])
.build()?;
```

`build()` compiles the glob patterns and assigns a uuid v7 `request_id`. It fails
if any pattern is syntactically invalid.

---

## Boundary enforcement summary

| Property | Mechanism |
|---|---|
| Path scope | `globset::GlobSet` compiled before dispatch; path violations return `PathViolation` |
| Token secrecy | `secrecy::SecretString` — zero-copy expose; redacted in Debug |
| Budget precision | `rust_decimal::Decimal` — no f64 in cost comparisons |
| Idempotency | `uuid::Uuid::now_v7()` on each `RequestId::new()` |
| Constant-time token compare | `authority_tokens_equal()` uses `subtle::ConstantTimeEq` |

---

## `NativeBootstrapExecutor`

Crate: `urace-executor` (`src/native_bootstrap.rs`)

The minimal fallback executor. Implements `ExecutorAdapter` using only built-in Rust
primitives — no network, no shell, no external services required. Used for
environment health checks, authority config validation, and budget sanity checks
during offline bootstrapping.

Supported `work_payload` commands:

| Command | Response |
|---|---|
| `"health_check"` | `{"status":"ok"}` |
| `"authority_check"` | `{"authority_configured":true}` |
| `"budget_check"` | `{"max_cost_usd":"<value>"}` |
| `"version"` | `{"version":"0.1.0","crate":"urace-executor"}` |
| anything else | `{"status":"unknown_command","command":"<payload>"}` |

Always reports `tokens_used: 0` and `actual_cost_usd: 0`.

---

## OpenHands Adapter

Crate: `urace-executor` (`src/openhands_adapter.rs`), gated by `--features openhands`.

Delegates software-engineering tasks to an OpenHands Agent Server via its
`/api/conversations` REST interface.

**Status: scaffolded, not operational by default.**

Requirements:

- `--features openhands` must be enabled at compile time.
- A running OpenHands Agent Server must be reachable at the configured `base_url`.
- `OpenHandsConfig::base_url` accepts an injected URL for test purposes (the mock
  server in `src/mock_openhands_server.rs` satisfies this in integration tests;
  the mock is `#[cfg(test)]`-only and never compiled into release builds).

Without a live endpoint, any call to `submit()` will return
`ExecutorAdapterError::Unavailable`.
