# Sprint 325 — `AgentCapabilityProfile` for all AIAgent implementations

**Date:** 2026-12-13  **Closes:** G216  **Status:** Done

`urace-executor/src/capability_profile.rs` — `CapabilityDimension` enum: `Planning`, `Reasoning`, `CodeGeneration`, `CodeReview`, `Refactoring`, `RepoManipulation`, `TerminalExecution`, `Documentation`, `Architecture`, `QuickFix`. `AgentCapabilityProfile { agent_id: String, class: ExecutorClass, scores: HashMap<CapabilityDimension, f64> }` where scores are static priors in [0.0, 1.0].

Static profiles (source of truth — overridden by `AutoTuner` learned scores after sufficient observations):

| Agent | Top dimensions |
|---|---|
| `openhands` | RepoManipulation=0.95, TerminalExecution=0.95, Refactoring=0.88, CodeReview=0.70 |
| `claude_agent` | Planning=0.95, Reasoning=0.95, Architecture=0.95, Documentation=0.95, CodeReview=0.92 |
| `codex` | CodeGeneration=0.95, CodeCompletion=0.97, QuickFix=0.95, Refactoring=0.90 |
| `langgraph` (feature) | Planning=0.85, Reasoning=0.80, RepoManipulation=0.60 |
| `mesh_llm` (feature) | CodeGeneration=0.80, Reasoning=0.78 (varies by pooled model) |

`ProfileRegistry` holds all registered profiles. `LoopContext` constructs `ProfileRegistry` at startup.

`AutoTuner` (Sprint 304) uses `(agent_id, dimension)` as the observation key — observed outcomes update learned scores on top of static priors. Prior weight = 10.0 so static profiles dominate until ~10 task observations per dimension.

Tests: `profile_registry_contains_all_registered_agents`; `openhands_top_dimension_is_repo_manipulation`; `claude_agent_top_dimension_is_planning`.
