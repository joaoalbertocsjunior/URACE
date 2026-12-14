# Sprint 317 — Feature-gated executor class registration for Cycle 38 adapters

**Date:** 2026-12-13  **Closes:** G208  **Status:** Done

Cycle 38 (Sprints 267–269) created LangGraph, Mesh-LLM, and Olas adapters behind Cargo feature flags (`default = []`). Sprint 283 created `ExecutorRegistry` but left these unregistered. This sprint closes the gap.

`urace/src/runtime_loop/loop_context.rs` — in `LoopContext::new()`, inside conditional compilation blocks:

```
#[cfg(feature = "langgraph")]
registry.register(LangGraphAdapter::class(), TrustLevel::Sandboxed);

#[cfg(feature = "mesh_llm")]
registry.register(MeshLlmAdapter::class(), TrustLevel::Sandboxed);

#[cfg(feature = "olas")]
registry.register(OlasAdapter::class(), TrustLevel::Federated);
```

Class assignments: `LangGraphAdapter` → `ExecutorClass::AIAgent` (inner-task workflow, Sandboxed — bounded to task scope, cannot affect outer lifecycle); `MeshLlmAdapter` → `ExecutorClass::LLMApi` (Sandboxed — inference only); `OlasAdapter` → `ExecutorClass::P2PPeer` (Federated — decentralized, reputation-gated).

Each registered adapter now flows through per-class retry, circuit breaker, output validation, input sanitization, and token budget enforcement introduced in Cycles 41 and 43. No bypass.

`urace/src/cli_runtime.rs` — `urace doctor` lists registered executor classes and their feature-flag status.

Tests: `langgraph_registered_when_feature_enabled`; `mesh_llm_absent_without_feature`; `olas_uses_p2p_peer_trust_level`.
