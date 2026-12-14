# Sprint 329 — Cycle 47 CI gate

**Date:** 2026-12-13  **Closes:** G221  **Status:** Done

`.github/workflows/release-gate.yml` — jobs added:

`executor-trait-proof`: `cargo test -p urace-executor -- executor_trait openhands_implements_executor native_fallback_implements_executor dispatch_uses_dyn_executor`.

`claude-agent-proof`: `cargo test -p urace-executor -- claude_agent_executes_planning claude_agent_respects_max_iterations` (advisory: requires `ANTHROPIC_API_KEY`; always-runs mock variant).

`codex-proof`: `cargo test -p urace-executor -- codex_executes_code_generation codex_returns_structured_output` (advisory: requires `OPENAI_API_KEY`; always-runs mock variant).

`capability-profile-proof`: `cargo test -p urace-executor -- profile_registry_contains_all_agents openhands_top_dimension claude_top_dimension`.

`hybrid-router-proof`: `cargo test -p urace-executor -- router_selects_claude_planning router_selects_openhands_repo router_selects_codex_generation subtask_routes_independently failed_agent_rerouted`.

`executor-pin-proof`: `cargo test -p urace -- pin_overrides_router pin_glob_matches pin_fallback_with_warning`.

`llm-api-agnostic-proof`: `cargo test -p urace-adapters -- llm_router_uses_first_available llm_router_falls_back intent_parser_uses_llm_router`.

`cycle-47-gate` hard gate depending on unit, tier1, cycle-46-gate, executor-trait-proof, capability-profile-proof, hybrid-router-proof, executor-pin-proof, llm-api-agnostic-proof. Claude-agent-proof and codex-proof are advisory (env-gated). CLAUDE.md updated: G213–G221 documented closed; Cycle 47 release gate row added.
