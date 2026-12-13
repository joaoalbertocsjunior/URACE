# Sprint 177 — AI task decomposition

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

A proposed goal with complex scope is decomposed into a subtask DAG. `IntentParser` returns a `ParsedIntent` with optional `subtasks: Vec<SubtaskSpec>`. Each `SubtaskSpec` carries `capability`, `version_hint: Option<String>`, and `sla_ms: Option<u64>`. `TaskSpec` gains these two fields. No LLM — decomposition uses scope keyword matching: connectors `"and"`, `"then"`, `"also"`, `"plus"`, `"as well as"` cause the input to be split into subtasks, each parsed independently for scope and capability.

## Background

- `urace-goals/src/intent_parser.rs` — added in Sprint 176; `ParsedIntent` currently has no subtask field
- `urace-work/src/task_spec.rs` — `TaskSpec` struct; missing `version_hint` and `sla_ms`
- `urace/tests/propose_intent.rs` — test file from Sprint 176; decomposition tests to be added here

## Changes required

### `urace-goals/src/intent_parser.rs`

Add `SubtaskSpec` struct:
```rust
pub struct SubtaskSpec {
    pub capability: String,
    pub version_hint: Option<String>,
    pub sla_ms: Option<u64>,
}
```

Add `subtasks: Vec<SubtaskSpec>` field to `ParsedIntent`.

Split logic in `parse()`: scan for split-connectors via regex; if found, split text at each connector and parse each segment into a `SubtaskSpec`. `capability` derived from scope keyword match on the segment. `version_hint` extracted from patterns like `"v1.2"` or `"version 2"`. `sla_ms` extracted from patterns like `"within 500ms"` or `"under 1s"` (convert to milliseconds).

### `urace-work/src/task_spec.rs`

Add optional fields to `TaskSpec`:
```rust
pub version_hint: Option<String>,
pub sla_ms: Option<u64>,
```

Both default to `None`. Existing construction sites use `..Default::default()` so this is additive.

### `urace/tests/propose_intent.rs`

Add test `propose_decomposition_splits_subtasks`: call `IntentParser::parse("reduce memory usage in executor and improve coverage in testing")` → assert `subtasks.len() == 2`; first subtask capability matches executor/memory scope; second matches testing/coverage scope.

## Acceptance criteria

```sh
cargo test -p urace --test propose_intent -- propose_decomposition_splits_subtasks
```

## What this closes

G127 — no AI task decomposition; `TaskSpec` has no version or SLA encoding, so multi-part goals are stored as monolithic entries with no routing hints.

## Dependencies

Sprint 176
