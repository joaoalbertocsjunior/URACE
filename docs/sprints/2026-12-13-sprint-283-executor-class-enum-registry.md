# Sprint 283 — ExecutorClass enum + per-class registry

**Date:** 2026-12-13  **Closes:** G172  **Prerequisite for:** Cycles 43–47

`urace-executor/src/executor_class.rs` — `ExecutorClass` enum: `AIAgent`, `LLMApi`, `NativeProcess`, `McpServer`, `P2PPeer`, `ExternalApi`. Defined in `urace-executor` (not `urace`) so all downstream crates can depend on it without a circular dep. Each variant carries `TrustLevel` (Sandboxed / Privileged / Federated). `ExecutorRegistry` maps class → `(TrustLevel, default_RetryPolicy_key)` — `RetryPolicy` referenced by key, not value, to avoid carrying `urace-config` types at this layer.

Concrete tagging (all in `urace/src/runtime_loop/loop_context.rs` where adapters are constructed): `OpenHandsAdapter` → `AIAgent/Sandboxed`; `NativeFallbackExecutor` → `NativeProcess/Privileged`; `ClaudeIntentParser` → `LLMApi/Sandboxed`; `EvmSettlementAdapter` → `ExternalApi/Privileged`; `LightningSettlementAdapter` → `ExternalApi/Privileged`; `P2PDispatch` path → `P2PPeer/Federated`. Feature-gated adapters (LangGraph, Mesh-LLM, Olas — Cycle 38) are conditionally registered inside `#[cfg(feature = "...")]` blocks in `LoopContext::new()` — gap G208 tracks this until Sprint 317.

`ExecutorClass` derives `Clone`, `Copy`, `Debug`, `Serialize`, `Deserialize`, `PartialEq`, `Eq`, `Hash` so it can be used as map key and carried in telemetry events without cloning issues.

Test: `registry_returns_correct_trust_level_per_class`; `feature_gated_adapters_absent_without_feature_flag`.
