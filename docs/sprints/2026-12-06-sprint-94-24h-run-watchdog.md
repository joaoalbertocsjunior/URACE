# Sprint 94 — 24h run watchdog: health file and stuck-loop detection

**Date:** 2026-12-06
**Status:** Planned

## Goal

A watchdog mechanism writes a heartbeat file `state/heartbeat` every cycle. An external process (systemd, cron, or the operator) can detect a stuck loop by checking the heartbeat file age. The daemon exits cleanly when the heartbeat file is deleted externally.

## Background

`run_one_cycle` in `cycle.rs` runs every `runtime_workflow.interval_seconds` seconds (default 10800 = 3 hours). The loop in `run_loop` (mod.rs) uses `tokio::time::interval`. There is currently no health file.

A stuck loop would manifest as `cycle.rs` blocking on a `.lock().await` or a long-running `dispatch_work` task. Since `dispatch_work` is spawned with `tokio::spawn` (cycle.rs:54), the cycle itself does not block. But the tokio runtime could be exhausted.

For 24h safe runs, operators need a way to verify the daemon is still alive without attaching a debugger.

## Gap

1. No heartbeat file written per cycle.
2. No clean-shutdown-on-file-deletion mechanism.
3. No watchdog documentation in `urace doctor`.
4. `run_loop` does not expose a "last heartbeat at" timestamp.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs`

Add `pub fn heartbeat_path(root: &Path) -> PathBuf { root.join("state").join("heartbeat") }`.

In `run_loop` (the main loop function), after each `run_one_cycle` completes:
```rust
// Write heartbeat: Unix timestamp in nanoseconds.
let now = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap_or_default()
    .as_nanos();
let _ = std::fs::write(heartbeat_path(&ctx.root), now.to_string());

// Shutdown-on-delete: if heartbeat file was deleted externally, exit cleanly.
// (Checked on next cycle — not a tight poll.)
```

### `core/crates/urace/src/runtime_loop/cycle.rs` — `run_one_cycle`

At the top of `run_one_cycle`, check for the shutdown sentinel:
```rust
let sentinel = ctx.root.join("state").join("shutdown");
if sentinel.exists() {
    info!("shutdown sentinel file found — stopping loop");
    let _ = ctx.event_bcast.send(RuntimeEvent::Shutdown);
    // Signal the loop to exit via event_tx.
    let _ = ctx.event_tx.send(LoopEvent::Shutdown).await;
    return Ok("shutdown_sentinel".to_string());
}
```

### `core/crates/urace/src/main.rs` — `handle_doctor`

Add watchdog section:
```
Watchdog:
  Heartbeat:  2026-12-06T14:32:01Z (12s ago)  [ok]
  ← or: no heartbeat file found [!!]
```

### `core/crates/urace/src/cli.rs`

Add `Commands::Stop` variant:
```
urace stop
```
Writes `~/.urace/state/shutdown` and waits for the daemon to exit (polls heartbeat file disappearance).

## Acceptance criteria

```sh
# Heartbeat file written after run:
urace run --cycles 1
ls -la ~/.urace/state/heartbeat
# → recent timestamp

# Shutdown sentinel:
touch ~/.urace/state/shutdown
# → daemon exits on next cycle

# Doctor check:
urace doctor
# → "Heartbeat: X seconds ago [ok]"

cargo test -p urace -- watchdog_heartbeat_written
cargo test  # workspace green
```

## Dependencies

Sprint 92 (safe mode), Sprint 69 (startup invariant checks)
