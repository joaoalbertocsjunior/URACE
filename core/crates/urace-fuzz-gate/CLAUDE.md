# urace-fuzz-gate

## Role
Bounded cargo-fuzz gate. For each touched `pub fn` with a fuzzable arg type (`Vec<u8>`, `String`, primitive), emit a target, run for `time_budget_secs_per_target`, fail on crash.

## Entry points
- src/lib.rs — `FuzzGate::evaluate`, `FuzzGate::is_fuzzable_type`, `FuzzGateParams`, `GateDecision`

## Local commands
cd core && cargo build -p urace-fuzz-gate -j1
cd core && cargo test --lib -p urace-fuzz-gate -j1

## Owned invariants
- Fails closed when cargo-fuzz is missing AND `required_for_e3 = true`; passes with `tracing::warn!` when not required.
- Total wall budget bounded by `max_total_secs`; per-target budget shrinks to fit remaining budget.
- `is_fuzzable_type` matches both `Vec<u8>` and `Vec < u8 >` (syn PrettyPrint form) — do not narrow the match.

## Pitfalls
- `cargo fuzz run` CWD is `sandbox_root`; corpus paths must be rooted in `corpus_root`.
- Non-`.rs` diff entries are skipped; do not strip the extension check — directory entries would crash fuzz.
- Error stderr is truncated to 500 chars in the failure reason; keep crash reports actionable, not full dumps.
