# urace-semdiff-gate

## Role
Tree-sitter semantic diff gate. Classifies each change (Renaming, FormattingOnly, SignatureChange, LogicChange, ...) and sums a weighted risk score. Fails when total exceeds `params.max_risk_score`.

## Entry points
- src/lib.rs — `SemdiffGate::evaluate`, `ChangeClass`, `GateDecision`

## Local commands
cd core && cargo build -p urace-semdiff-gate -j1
cd core && cargo test --lib -p urace-semdiff-gate -j1

## Owned invariants
- `ChangeClass` classification is deterministic given identical tree-sitter grammar versions; never non-determinize it.
- Risk score is additive; per-class weights live in `SemdiffGateParams`.
- `FormattingOnly` contributes zero risk and must never upgrade to a higher class on reclassification.

## Pitfalls
- Tree-sitter grammar updates can shift AST node names; pin the grammar version with tests covering each `ChangeClass` variant.
- Do not bypass by flagging a logic change as `Renaming` — `SignatureChange` must fire whenever the public signature mutates.
- Score threshold defaults are advisory; crates with stricter needs override via `ProfileConfig`.
