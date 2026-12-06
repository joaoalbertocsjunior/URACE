# Sprint 103 — Operator error messages: actionable, non-technical

**Date:** 2026-12-06
**Status:** Planned

## Goal

All user-facing error messages (CLI output, `urace doctor`, startup failures) are actionable: they tell the operator exactly what to do next, not just what went wrong. No error message starts with a Rust type path or ends with `unwrap called on None`.

## Background

Current errors visible to operators include:
- `"goal store failed to open: journal error: ..."` (mod.rs if Sprint 69 is not done).
- `"config warning: ..."` (main.rs:63) — no action suggested.
- `"ANTHROPIC_API_KEY not set; falling back to stub"` — no suggestion to set it.
- `"task targets protected governance path — quarantined"` — no suggestion on how to unquarantine.

The `handle_doctor` function in `main.rs` already uses `[ok]`/`[!!]` notation. All other commands should follow the same pattern.

## Gap

1. No consistent error message format across commands.
2. Many `warn!` and `error!` log lines are written to stderr but not to stdout for operator visibility.
3. No "how to fix" suffix on common failure modes.
4. `urace run` exits with generic `anyhow` errors that may contain internal Rust panics.

## Changes required

### `core/crates/urace/src/main.rs`

Create `fn actionable_error(msg: &str, suggestion: &str) -> String`:
```rust
format!("[ERROR] {}\n  → Fix: {}", msg, suggestion)
```

Replace all `eprintln!("config warning: {e}")` with:
```rust
eprintln!("{}", actionable_error(&e, "Run `urace config validate` for details"));
```

### `core/crates/urace/src/bootstrap.rs`

When `ANTHROPIC_API_KEY` is absent, add suggestion:
```
  → Fix: set ANTHROPIC_API_KEY=sk-ant-... or run `urace init` to configure
```

When settlement key is absent:
```
  → Fix: set STRIKE_API_KEY=... or run `urace config set settlement.rail none`
```

### `core/crates/urace/src/main.rs` — `handle_run`

Wrap the `LoopContext::new(...)` error:
```rust
.context("Failed to start URACE runtime. Run `urace doctor` to diagnose the issue.")?
```

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

Change `warn!(task_id = ..., "task targets protected governance path — quarantined")` to include:
```
Run `urace work clear-quarantine <task_id>` to unblock
```
Add `WorkCommands::ClearQuarantine { task_id }` to `cli.rs` and implement in `handle_work`.

## Acceptance criteria

```sh
# No API key → clear message:
unset ANTHROPIC_API_KEY
urace run --cycles 1 2>&1 | grep "Fix:"
# → "Fix: set ANTHROPIC_API_KEY=..."

# Corrupt config → actionable:
echo 'auto_goals: {quality_threshold: 2.0}' >> ~/.urace/config.yaml
urace run 2>&1 | grep "Fix:"
# → "Fix: Run `urace config validate`"

cargo test -p urace -- actionable_error_messages
cargo test  # workspace green
```

## Dependencies

Sprint 67 (config validation), Sprint 69 (startup invariants), Sprint 95 (init wizard)
