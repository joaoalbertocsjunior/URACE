# Sprint 69 — LoopContext startup invariant checks

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

`LoopContext::new` checks all critical invariants at startup and returns `Err` with a descriptive message rather than silently continuing with broken state. `urace run` surfaces these errors to the operator.

## Background

`LoopContext::new` in `core/crates/urace/src/runtime_loop/mod.rs:222` currently:
- Logs `error!` for authority config issues (line 358) but does **not** return `Err`.
- Logs `error!` for settlement threshold = 0 (line 386) but continues.
- Skips the settlement fingerprint mismatch Err return when `URACE_SKIP_SETTLEMENT_GUARD=1` (implicit).
- Uses `unwrap_or_else` for journal opens (goal store, audit, telemetry) with silent in-memory fallbacks.

The CLAUDE.md invariant says "No silent swallowing" in financial, signing, and authority paths. The goal store and credit ledger are financial paths.

The `GoalStore::open` at line 253 uses `unwrap_or_else` → `GoalStore::in_memory()`. If the journal fails to open (permissions, disk full), goals are silently lost on restart.

## Gap

1. `GoalStore::open` failure silently falls back to in-memory — data loss on restart.
2. `CreditLedger` open failure is not handled in `LoopContext::new` (it panics via unwrap in several places).
3. Authority config validation logs ERROR but doesn't halt startup.
4. No startup invariant check validates that `state/` directory is writable.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext::new`

Change `GoalStore::open` from `unwrap_or_else(in_memory)` to propagate error:
```rust
let goal_store = GoalStore::open(state_dir.join("goals.jsonl"), hmac_key)
    .map_err(|e| anyhow::anyhow!("goal store failed to open: {e} — cannot proceed (data loss risk)"))?;
```

Change telemetry and audit opens to log a warning but NOT fall back silently for the audit ledger (audit is a security path):
```rust
let audit = AuditLedger::open(state_dir.join("audit.jsonl"), hmac_key)
    .map_err(|e| anyhow::anyhow!("audit ledger failed to open: {e}"))?;
```
Telemetry may remain `unwrap_or_else(no_op)` since it is best-effort.

Add a writable-state-dir probe at the top of `LoopContext::new`:
```rust
let probe_path = state_dir.join(".write_probe");
std::fs::write(&probe_path, b"ok")
    .map_err(|e| anyhow::anyhow!("state directory is not writable: {e}"))?;
let _ = std::fs::remove_file(&probe_path);
```

Add hard-error branches for authority config violations:
```rust
Autonomy::Conservative | Autonomy::Balanced => {
    if authority_config.autonomy.window_secs() == 0 {
        return Err(anyhow::anyhow!("authority config: window_secs is 0 — fix config"));
    }
}
```

### `core/crates/urace/src/main.rs` — `handle_run`

The existing `handle_run` constructs `LoopContext::new(...)?` which already propagates errors. Verify this `?` is present and the error is printed before exit.

### `core/crates/urace/tests/startup_invariants.rs` (new)

```
1. Create a tempdir with no write permissions on the state subdir.
2. Assert LoopContext::new returns Err containing "not writable".
3. Create a corrupt goals.jsonl; assert LoopContext::new returns Err containing "goal store".
```

## Acceptance criteria

```sh
# Corrupt state dir triggers clear error
cargo test -p urace -- startup_invariant_unwritable_state

# Corrupt goals.jsonl triggers clear error
cargo test -p urace -- startup_invariant_corrupt_goal_store

# Normal startup still works
cargo test -p urace -- startup_invariant_happy_path

cargo test  # workspace green
```

## Dependencies

Sprint 67 (config validation), Sprint 56 (executor startup path)
