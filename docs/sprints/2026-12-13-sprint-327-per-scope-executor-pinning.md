# Sprint 327 — Per-scope executor class configuration and agent pinning

**Date:** 2026-12-13  **Closes:** G218  **Status:** Done

`urace-config` crate — `ScopeExecutorPin { scope_pattern: String, executor_class: ExecutorClass, agent_id: Option<String> }`. `RuntimeConfig` gains `scope_executor_pins: Vec<ScopeExecutorPin>` (default empty — full routing freedom). Pattern matching: glob-style (`"review/*"` matches `"review/auth"`, `"review/ledger"`).

`urace/src/runtime_loop/work_dispatch.rs` — before routing a task, check `scope_executor_pins` for a match. If matched: use the pinned `executor_class` and `agent_id` override instead of `HybridAIAgentRouter`. If the pinned agent is unavailable (circuit open), fall back to routing (not to a different pin — the pin is an operator intent, not a hard constraint; fallback is logged as a warning).

`urace/src/cli.rs` — `urace configure executor-pin add --scope <pattern> --class <class> [--agent <agent_id>]`; `urace configure executor-pin list`; `urace configure executor-pin remove --scope <pattern>`. Writes to `config.yaml`, prints "Restart required."

Example pins an operator might set:
- `scope="review/*" class=AIAgent agent=claude_agent` — all review tasks go to Claude
- `scope="implement/*" class=AIAgent agent=openhands` — all implementation tasks go to OpenHands
- `scope="fix/*" class=AIAgent agent=codex` — quick fixes go to Codex

Tests: `pin_overrides_hybrid_router`; `pin_glob_matches_subscopes`; `unavailable_pinned_agent_falls_back_with_warning`; `pin_removed_restores_routing`.
