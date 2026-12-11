# Sprint 152 — Operator-defined goal templates

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace goal template add <name> "<intent>"` persists a template to `state/goal_templates.jsonl`. `urace goal template list` shows all saved templates. `urace run --template <name>` loads the named template's intent and passes it directly to `ClaudeAutoPlanner`, bypassing the inspection phase.

## Background

`urace-goals/src/inspection.rs` (2,252 lines) contains the auto-derive logic that scans the project to produce an intent string before goal creation. For recurring, well-understood improvement tasks this scan is unnecessary overhead.

Sprint 97 (operator-defined goal templates) was planned then deferred Post-MVP. The goal state machine in `urace-goals/src/` accepts a pre-formed intent string; the missing piece is a persistent template store and CLI wiring to supply it.

`state/goal_templates.jsonl` follows the existing append-only JSONL convention. Each row: `{name, intent, created_at_unix}`. The file is gitignored (state files).

## Changes required

### `core/crates/urace-goals/src/template_store.rs` (new)

```rust
pub struct TemplateStore { path: PathBuf }

impl TemplateStore {
    pub fn open(state_dir: &Path) -> Result<Self>;
    pub fn add(&self, name: &str, intent: &str) -> Result<()>;
    pub fn get(&self, name: &str) -> Result<Option<GoalTemplate>>;
    pub fn list(&self) -> Result<Vec<GoalTemplate>>;
}

pub struct GoalTemplate { pub name: String, pub intent: String, pub created_at_unix: u64 }
```

### `core/crates/urace/src/cli/goals.rs`

Add `template add <name> <intent>` and `template list` subcommands that delegate to `TemplateStore`.

### `core/crates/urace/src/runtime_loop/cycle.rs`

In `run_one_cycle()`, if `--template <name>` is set, load template intent and pass to planner; skip the `inspect_project()` call.

## Acceptance criteria

```sh
cargo test -p urace-goals -- goal_template_persisted_and_retrieved
cargo test -p urace -- run_with_template_bypasses_inspection
cargo test --workspace
```

`goal_template_persisted_and_retrieved`: adds a template, retrieves by name, asserts intent matches.
`run_with_template_bypasses_inspection`: runs cycle with `--template`, asserts `inspect_project` not called and planner received the template intent.

## Why this is not a rabbit hole

Sprint 97 deferred operator-defined goal templates because the stub planner and demo-repo goals were sufficient for MVP. Post-MVP, operators need to seed their own improvement targets without editing config files directly. This sprint adds `goal_templates` to `RuntimeConfig` and seeds them on cold-start — the same mechanism that the auto-goals path already uses, extended to operator-supplied entries.

## Dependencies

Sprint 120 (MVP baseline)
