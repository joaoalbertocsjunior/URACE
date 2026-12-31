# urace-executor

## Role
Sandboxed executor pool: runs LLM-generated code with credential isolation, capability profiles, and a hybrid AI router across adapters (Claude, Codex, OpenHands).

## Entry points
- src/lib.rs — module surface and re-exports
- src/executor_trait.rs — the `Executor` trait all adapters implement
- src/claude_agent_adapter.rs, src/codex_adapter.rs, src/codex_executor.rs, src/openai_adapter.rs, src/ollama_adapter.rs, src/aider_adapter.rs — concrete adapters
- src/hybrid_router.rs — `HybridAIAgentRouter` (routing across adapters)
- src/cgroup.rs, src/baseline_isolation.rs, src/capability_profile.rs — sandbox + capability gating
- src/determinism_guard.rs, src/evidence_cache.rs, src/execution_contract.rs — reproducibility/evidence

## Local commands
cd core && cargo build -p urace-executor -j1
cd core && cargo test --lib -p urace-executor -j1

## Owned invariants
- Gap-bridge invariant: executor gap-closing tasks are authority-gated via the same `AuthorizationPipeline` path — never dispatch gap-bridge work directly.

## Pitfalls
- All executors must implement `executor_trait::Executor`; do not add ad-hoc call sites — route through `hybrid_router.rs`.
- Trait-object coercion: adapters are erased behind `Box<dyn Executor>`; preserve `Send + Sync` bounds.
- Capability profile and cgroup hooks are mandatory; do not call executors without `capability_profile` + isolation.
- `mock_openhands_server.rs` is test-only.
