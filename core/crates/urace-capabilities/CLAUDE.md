# urace-capabilities

## Role
Native semantic composition engine: recursive capability decomposition, composition, gap detection, provenance tracking, validation.

## Entry points
- src/lib.rs — exports.
- src/capability.rs — Capability type and provenance.
- src/decomposition.rs — recursive decomposition.
- src/composition.rs — compose child capabilities into a parent.
- src/gap_detector.rs — detect uncovered gaps.
- src/validation.rs — shape and invariant checks.

## Local commands
cd core && cargo build -p urace-capabilities -j1
cd core && cargo test --lib -p urace-capabilities -j1

## Pitfalls
- Composition authority amplification is forbidden; composed authority must stay ⊆ union of fragment authorities — enforced in urace-exchange/src/composition.rs (not here). Keep this crate's composition pure data.
- petgraph is a dep; keep graph construction deterministic — hash stability depends on insertion order.
- Gap detector output drives executor dispatch; same authority gate applies downstream.
