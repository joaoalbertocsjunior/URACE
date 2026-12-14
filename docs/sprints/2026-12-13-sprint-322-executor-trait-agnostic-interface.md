# Sprint 322 — `Executor` trait: agnostic interface for all executor classes

**Date:** 2026-12-13  **Closes:** G213  **Status:** Done

`urace-executor/src/executor_trait.rs` — `pub trait Executor: Send + Sync` with single required method `fn execute(&self, task: &TaskSpec) -> ExecutorResult` plus optional `fn class(&self) -> ExecutorClass` (default: `ExecutorClass::AIAgent`). `ExecutorResult { task_id: String, output: ExecutorOutput, cost_type: CostType, executor_class: ExecutorClass, tokens_used: Option<u64>, latency_ms: u64 }`. `ExecutorOutput` enum: `Structured(Value)` / `PlainText(String)` / `Empty` — matches per-class validation output from Sprint 285.

All existing concrete adapters implement `Executor`: `OpenHandsAdapter` → `class() = AIAgent`; `NativeFallbackExecutor` → `class() = NativeProcess`; `EvmSettlementAdapter` / `LightningSettlementAdapter` → `class() = ExternalApi`. Intent parser is NOT an `Executor` — it is a pre-dispatch step, not a task executor.

`urace/src/runtime_loop/work_dispatch.rs` — dispatch path holds `Arc<dyn Executor>` per registered class rather than concrete adapter types. `LoopContext` gains `executor_for_class(class: ExecutorClass) -> Option<Arc<dyn Executor>>`. This makes hot-swapping possible at construction time without code changes.

`urace-executor/src/lib.rs` — `pub use executor_trait::{Executor, ExecutorResult, ExecutorOutput}`.

Tests: `openhands_implements_executor_trait`; `native_fallback_implements_executor_trait`; `dispatch_uses_dyn_executor`.
