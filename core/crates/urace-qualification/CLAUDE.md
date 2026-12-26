# urace-qualification

## Role
Peer qualification engine: quality scoring, evidence admissibility, multi-evaluator consensus, mint-gate proof, delivery and outcome verification.

## Entry points
- src/lib.rs — module surface
- src/quality_scorer.rs, src/quality_floor.rs — score + floor
- src/mint_gate_proof.rs — proof that `score_delta > 0` before mint
- src/evidence_admissibility.rs — evidence-grade gate (E0..E3+)
- src/multi_evaluator.rs, src/consensus_math.rs, src/distributed_evaluator.rs — cross-evaluator consensus
- src/delivery_proof.rs, src/outcome_verification.rs, src/receipt_handler.rs — delivery + outcome
- src/benchmark_*.rs — qualification benchmarks (some duplication with urace-benchmarking)

## Local commands
cd core && cargo build -p urace-qualification -j1
cd core && cargo test --lib -p urace-qualification -j1

## Owned invariants
- Evidence grade invariant: no E0 claim satisfies E3+ acceptance. Grade feeds `QualityScorer`; unverified (E0) claims score 0.0 after discount.
- Mint gate: `score_delta > 0` enforced by `mint_gate_proof.rs` before any UCR mint path.

## Pitfalls
- Scorer inputs include evidence grade — adding a new input requires updating admissibility and scorer together.
- Several benchmark files overlap `urace-benchmarking`; check both when adding a new benchmark category.
- Appeal paths run through `appeal.rs`; do not shortcut them for "obvious" rejections.
