# Sprint 92 — Safe autonomous mode: Balanced autonomy as default for 24h runs

**Date:** 2026-12-06
**Status:** Planned

## Goal

A new `urace run --safe` flag sets `Autonomy::Balanced` with explicit financial-scope delegation requirements. The daemon can run unsupervised for 24 hours without spending more than a configurable daily budget. `urace doctor` reports safe-mode status.

## Background

`Autonomy` is defined in `core/crates/urace-authority/src/lib.rs` (or `authority.rs`). The `RuntimeConfig::optimized()` profile sets `AuthorityConfig::default()` which is `Autonomy::Full`. Full autonomy bypasses budget window checks for non-financial scopes.

`BudgetWindow::from_autonomy(&authority_config.autonomy)` in `mod.rs:373` creates the rolling window. For `Balanced`, the window has `window_secs` and `max_ops` limits.

A "safe mode" for 24h runs should:
- Use `Autonomy::Balanced` with a 1-hour window and 100 operations/window.
- Require explicit `financial_operations` delegation for any settlement.
- Set `max_total_usd` to a configurable daily limit (default $1.00).
- Disable `auto_deploy` in `runtime_workflow`.

## Gap

1. No `--safe` flag on `urace run`.
2. No `safe_mode` config section or preset.
3. `RuntimeConfig::optimized()` is the only named preset; no "safe" equivalent.
4. No doctor check for 24h daily budget ceiling consumption.

## Changes required

### `core/crates/urace/src/cli.rs`

Add to `RunArgs`:
```rust
/// Run in safe mode: Balanced autonomy, $1/day budget ceiling, no auto-deploy.
#[arg(long)]
pub safe: bool,
```

### `core/crates/urace/src/config.rs`

Add `RuntimeConfig::safe_mode() -> Self`:
```rust
pub fn safe_mode() -> Self {
    let mut cfg = Self::optimized();
    cfg.resources.max_total_usd = 1.0;
    cfg.runtime_workflow.auto_deploy = false;
    cfg.mcp.enabled = false;
    cfg
}
```

### `core/crates/urace/src/main.rs` — `handle_run`

If `args.safe`:
```rust
let config = RuntimeConfig::safe_mode();
// Override authority_config with Balanced:
// (LoopContext::new will use default Full; we need to pass Balanced explicitly)
```

Add `authority_mode: Option<Autonomy>` to `LoopContext::new` signature (or config field).

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext::new`

Read `config.authority_mode` (new config field) to override `AuthorityConfig::default()`:
```rust
let authority_config = match config.authority_mode {
    Some(mode) => AuthorityConfig { autonomy: mode, ..Default::default() },
    None => AuthorityConfig::default(),
};
```

Add `authority_mode: Option<Autonomy>` to `RuntimeConfig`.

### `core/crates/urace/src/main.rs` — `handle_doctor`

Add safe-mode section:
```
Autonomy:
  Mode:        Balanced  ← or Full
  Daily budget: $1.00 (spent today: $0.12)
  Auto-deploy: disabled
```

## Acceptance criteria

```sh
urace run --safe --cycles 5
# runs with Balanced autonomy, $1 daily budget, no auto-deploy

urace doctor
# shows "Autonomy: Balanced" and daily budget consumption

cargo test -p urace -- safe_mode_config_preset
cargo test  # workspace green
```

## Dependencies

Sprint 59 (cost ceiling), Sprint 67 (config validation)
