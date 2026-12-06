# Sprint 67 — Auto-goals config validation and sane defaults

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

`urace run` validates `AutoGoalsConfig` on startup and rejects obviously wrong values with a clear error rather than silently running with broken settings. `urace config validate` checks all numeric fields.

## Background

`AutoGoalsConfig` in `core/crates/urace/src/config.rs` has:
- `max_task_age_cycles: u64` — no upper bound check
- `stuck_goal_timeout_secs: u64` — no lower bound check
- `max_concurrent_tasks: u32` — no upper bound check
- After Sprint 58: `quality_threshold: f64` — no range check
- After Sprint 61: `max_passes: u32` — no upper bound check

The `LoopContext::new` function at `mod.rs:339` does validate `authority_config` but does not validate `auto_goals`.

`bootstrap::run` in `core/crates/urace/src/bootstrap.rs` calls config loading but only collects `validation_errors` — these are printed as warnings, not hard errors (main.rs:63).

## Gap

1. Invalid `quality_threshold` (e.g. 2.0 or -1.0) is silently clamped at the scorer, not rejected at config parse.
2. `max_concurrent_tasks = 0` is valid but would prevent any work from being dispatched.
3. `stuck_goal_timeout_secs = 1` causes all goals to reset every cycle (pathological).
4. No `urace config validate` subcommand that checks all fields and reports issues.

## Changes required

### `core/crates/urace/src/config.rs`

Add method `RuntimeConfig::validate() -> Vec<String>`:
- Checks `auto_goals.quality_threshold` is in `[0.0, 1.0]`.
- Checks `auto_goals.max_concurrent_tasks >= 1`.
- Checks `auto_goals.stuck_goal_timeout_secs` is 0 (disabled) or >= 60.
- Checks `resources.max_total_usd >= 0.0`.
- Checks `network.port` is not 0 when `network.enabled`.
- Returns list of validation error strings.

### `core/crates/urace/src/bootstrap.rs`

After loading config, call `config.validate()` and merge results into `boot.validation_errors`.

### `core/crates/urace/src/main.rs` — `handle_run`

If `boot.validation_errors` contains any **hard** errors (quality threshold out of range, max_concurrent_tasks = 0), return `Err` with a clear message rather than continuing.

Categorize in `validate()`: return `(Vec<String>, Vec<String>)` for (warnings, errors) — errors block startup.

### `core/crates/urace/src/cli.rs`

Add `ConfigCommands::Validate` variant (or reuse existing config subcommand).

### `core/crates/urace/src/main.rs`

Handle `ConfigCommands::Validate`: load config, run `validate()`, print all issues with `[WARN]`/`[ERROR]` prefix, exit with code 1 if any errors.

## Acceptance criteria

```sh
# Hard error: quality threshold out of range
echo 'auto_goals: {quality_threshold: 2.0}' > ~/.urace/config.yaml
urace run
# → "config error: quality_threshold must be in [0.0, 1.0]" and exit 1

# Validate subcommand
urace config validate
# → prints issues or "config OK"

# Unit test
cargo test -p urace -- config_validate_errors

cargo test  # workspace green
```

## Dependencies

Sprint 58 (quality_threshold config field), Sprint 59 (max_total_usd field)
