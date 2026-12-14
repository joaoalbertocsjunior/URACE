# Sprint 323 — `ClaudeAgentAdapter`: Claude agentic API as AIAgent executor

**Date:** 2026-12-13  **Closes:** G214  **Status:** Done

`urace-executor/src/claude_agent_adapter.rs` — `ClaudeAgentAdapter` implements `Executor` with `class() = ExecutorClass::AIAgent`. Uses Anthropic Messages API with `tools` (tool_use block) and `computer_use` or extended thinking for multi-step agentic tasks. Config: `model: String` (default `claude-sonnet-4-6`), `max_tokens: u32` (default 8192), `thinking_budget_tokens: Option<u32>`. Reads `ANTHROPIC_API_KEY` from env. `execute()`: sends task description as user message; if model returns `tool_use` blocks, executes allowed tools (file_read, file_write, bash — sandboxed via LayerDiffEnforcer); iterates until `end_turn` or `max_iterations` (default 10). Returns full conversation as `ExecutorOutput::Structured` with `result` field.

Best-suited capabilities captured in `AgentCapabilityProfile` (Sprint 325): planning=0.95, reasoning=0.95, code_review=0.92, documentation=0.95, architecture=0.95, code_generation=0.85, repo_manipulation=0.60, terminal_execution=0.50.

`ExecutorConfig` gains `claude_agent_model: String` (default `claude-sonnet-4-6`). Feature-gated: `#[cfg(feature = "claude_agent")]` — enabled by default (`default = ["claude_agent"]`) since `ANTHROPIC_API_KEY` is already required for intent parsing.

Tests: `claude_agent_executes_planning_task`; `claude_agent_respects_max_iterations`; `claude_agent_absent_without_api_key`.
