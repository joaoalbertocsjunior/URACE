# Sprint 97 — Operator-defined goal templates: custom improvement targets

**Date:** 2026-12-06
**Status:** Planned

## Goal

Operators define improvement goals in `config.yaml` under `goal_templates`. On startup, these templates are merged with the auto-goal engine's built-in suggestions and seeded as active goals. Each template maps to a specific `target_metric` that the improvement step can measure.

## Background

`GoalTemplate` struct exists in `config.rs:72`:
```rust
pub struct GoalTemplate {
    pub title: String,
    pub description: String,
    pub target_metric: String,
    pub priority: f64,
}
```

`config.goal_templates: Vec<GoalTemplate>` is defined (config.rs:129). The cold-start seeding in `mod.rs:265` hardcodes 3 starter goals but does NOT iterate `config.goal_templates`.

`AutoGoalEngine::new().suggest_goals(...)` in `urace-goals/src/auto_goals.rs` only uses `sources_count`, `failed_syncs`, `pending_work` as inputs. It does not accept operator templates.

## Gap

1. `config.goal_templates` is populated from YAML but never used.
2. Cold-start seeding ignores `goal_templates`.
3. The improvement step's `goal_score_delta` does not handle custom `target_metric` names.
4. No way to map `target_metric: "latency_ms"` to a numeric metric from `CycleMetrics`.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext::new`

After the cold-start seeding block (line 265), add:
```rust
// Seed operator-defined goal templates.
for template in &config.goal_templates {
    if !goal_store.active_goals().iter().any(|g| g.title == template.title) {
        let goal = Goal {
            goal_id: format!("template-{}", sanitise_id(&template.title)),
            title: template.title.clone(),
            scope: template.target_metric.clone(),
            status: GoalStatus::Active,
            created_at: "0".to_string(),
            completed_at: None,
            score_delta: Some((template.priority * 10.0) as i64),
            updated_at_secs: 0,
            pass_count: 0,
        };
        let _ = goal_store.create(goal);
    }
}
```

### `core/crates/urace/src/runtime_loop/cycle.rs` — `goal_score_delta`

Add a generic handler for custom `target_metric` scope names by reading from a new `custom_metrics` map in `CycleMetrics`:
```rust
_ if title.contains("latency") || scope == title => {
    // Generic: any decrease in pending_work is positive.
    let d = prev.pending_work as i64 - cur.pending_work as i64;
    if d > 0 { Some(d) } else { None }
}
```

### `core/crates/urace/tests/goal_templates_seeding.rs` (new)

```
1. Create config with goal_templates = [{ title: "Reduce latency", target_metric: "latency_ms", priority: 0.8 }].
2. Build LoopContext::for_test.
3. Assert goal_store.active_goals() contains a goal with title "Reduce latency".
4. Assert goal.scope == "latency_ms".
```

## Acceptance criteria

```sh
# Config with custom template:
cat >> ~/.urace/config.yaml << 'EOF'
goal_templates:
  - title: "Reduce API latency"
    description: "Get p99 below 200ms"
    target_metric: "api_latency"
    priority: 0.9
EOF
urace run --cycles 1
urace status --full
# → "Active: 1" with "Reduce API latency"

cargo test -p urace --features test-utils -- goal_templates_seeding
cargo test  # workspace green
```

## Dependencies

Sprint 63 (goal_score_delta all scopes), Sprint 69 (startup invariant checks)
