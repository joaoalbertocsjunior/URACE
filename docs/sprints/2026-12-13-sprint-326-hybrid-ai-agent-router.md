# Sprint 326 — `HybridAIAgentRouter`: capability-aware routing between AIAgent implementations

**Date:** 2026-12-13  **Closes:** G217  **Status:** Done

`urace-executor/src/hybrid_router.rs` — `HybridAIAgentRouter` implements `Executor` with `class() = ExecutorClass::AIAgent`. It is a meta-executor: holds a `ProfileRegistry` and a set of registered `Arc<dyn Executor>` for the AIAgent class. `execute()` routing logic:

1. **Explicit override**: if `task.agent_hint` is set (from `--agent` flag or per-scope config), route directly.
2. **Capability match**: map `task.scope` and `task.subtasks` to `CapabilityDimension` tags (via `scope_to_dimensions()`); score each registered agent by weighted sum of profile scores for those dimensions.
3. **AutoTuner learned scores**: blend profile scores with `AutoTuner::sample(agent_id, task_type)` (Thompson Sampling). Blending: `0.6 * profile_score + 0.4 * learned_score` (configurable weights in `AutoTuneConfig`).
4. **Route to highest scorer**; on failure, circuit breaker trips that agent and re-routes to next best.

**Subtask-level routing**: if `task.subtasks` is non-empty (`SubtaskSpec` from Sprint 177), each subtask is scored independently and may route to a different agent. Results are merged. This enables hybrid use within a single parent task: Claude plans + Codex generates + OpenHands executes.

`scope_to_dimensions()`: keyword mapping — "implement"/"build"/"refactor" → `RepoManipulation`, `CodeGeneration`; "review"/"audit" → `CodeReview`; "plan"/"design"/"architecture" → `Planning`, `Architecture`; "document" → `Documentation`; default → all dimensions equally weighted.

`LoopContext` registers `HybridAIAgentRouter` as the `AIAgent` class executor when > 1 AIAgent adapter is available; otherwise uses the single registered adapter directly.

Tests: `router_selects_claude_for_planning_task`; `router_selects_openhands_for_repo_task`; `router_selects_codex_for_code_generation`; `subtask_routes_independently`; `failed_agent_rerouted_to_next_best`.
