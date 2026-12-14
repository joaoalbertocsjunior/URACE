# Sprint 281 — Compile-time enforcement preventing governance kernel bypass

**Date:** 2026-12-13  **Closes:** G226  **Status:** Done

`work_dispatch.rs` gains `#[must_use]` on `ReconciliationVerdict` and `EvidenceVerdict` return types and `#[deny(unused_must_use)]` at file top — any code path that skips governance kernel return values is a compile error; `static_assertions::assert_impl_all!` checks verify `LoopContext` has `reconciliation_engine`, `accepted_state`, and `evidence_pipeline` fields; test `governance_kernel_cannot_be_bypassed` proves the invariant is structural; OR ELSE can never happen again.
