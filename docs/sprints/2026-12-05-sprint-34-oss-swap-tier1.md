# URACE Sprint 34 — OSS Swap Tier 1

**Sprint start:** 2026-12-05
**Objective:** Replace five custom implementations with battle-proven OSS crates. No protocol or invariant changes — pure refactors with equivalent or superior semantics.

---

## Items

| # | What | Crate | Files |
|---|------|-------|-------|
| 1 | Shell `curl` subprocess | `reqwest` (workspace dep) | `urace-ledger/src/journal.rs` |
| 2 | 3× hand-rolled rate limiters | `governor` | `urace-p2p/src/rate_limiter.rs`, `net_rate_limit.rs`, `urace-work/src/work_market.rs` |
| 3 | Inline Union-Find in cartel guard | `petgraph::unionfind::UnionFind` | `urace-p2p/src/cartel_guard.rs` |
| 4 | Topological sort in planner | `petgraph::algo::toposort` | `urace-work/src/implementation_sequence.rs` |
| 5 | Config `validate()` hand-written checks | `garde` derive macros | `urace/src/config.rs` |

---

## Invariants preserved

- Append-only HMAC-chained journal: untouched
- §62z authority boundary: untouched
- `RegistrationTimeLock` cartel guard logic: untouched (only the UF primitive swapped)
- Settlement fingerprint: untouched
- All existing test semantics: preserved

---

## Definition of Done

1. `reqwest` replaces `curl` subprocess in `write_checkpoint`; error is logged non-fatally.
2. `governor` replaces token-bucket in `rate_limiter.rs`, sliding-window in `net_rate_limit.rs`, and bid-window in `work_market.rs`. Public API surface unchanged.
3. `petgraph::unionfind::UnionFind` replaces inline UF in `cartel_guard.rs`. Cartel detection semantics unchanged.
4. `petgraph::algo::toposort` replaces custom DAG sort in `implementation_sequence.rs`.
5. `garde` derive macros replace hand-written `validate()` in `config.rs`.
6. `cargo build` clean; all existing tests pass.
