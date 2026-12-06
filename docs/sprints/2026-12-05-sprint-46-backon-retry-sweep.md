# Sprint 46 — backon retry sweep

**Date:** 2026-12-05  
**Branch:** main

## Goal

Close G6: replace hand-rolled exponential backoff loops with `backon::ExponentialBuilder`
in the two settlement modules that contain retry logic.

## Scope

Manual backoff candidates evaluated:
| Location | Pattern | Action |
|---|---|---|
| `managed_lightning.rs` `with_retry()` | `for attempt in 0..n { delay_ms *= 2 }` | Replaced with backon |
| `evm.rs` `with_evm_retry()` | identical pattern | Replaced with backon |
| `circuit_breaker.rs` `backoff_secs()` | state-machine class-based backoff | Left — not a retry closure |
| `lifecycle_failure.rs` `2^n` formula | attempt-counter-driven delay table | Left — not a retry closure |
| `mesh_llm_passthrough.rs` poll loop | fixed-interval status polling | Left — polling, not retrying |

## Changes

### `workspace Cargo.toml`
Added `backon = "0.4"` to workspace dependencies.

### `urace-settlement/Cargo.toml`
Added `backon.workspace = true`.

### `managed_lightning.rs`

Removed `with_retry()` (38 lines) and `is_retryable()`.  
Added `lightning_retry()` builder helper (5 lines).  
Updated 2 call sites:

```rust
// before
match with_retry(3, 1_000, attempt) { ... }

// after
match attempt.retry(&lightning_retry())
    .when(|e| matches!(e, SettlementError::NetworkError(_)))
    .call() { ... }
```

### `evm.rs`

Removed `with_evm_retry()` (27 lines).  
Added `evm_retry(min_delay_ms)` builder helper (5 lines).  
Updated 4 call sites with `evm_retry(1_000)` (3 sites) and `evm_retry(500)` (1 site).

## Result

51 settlement tests pass, 0 regressions. Full workspace green.
