# urace-conformance

## Role
Conformance test-vector harness. No business logic — only `Vector`, `VectorSet`, `Verdict`, `Report`, `Harness` trait, and `run_set`.

## Entry points
- src/lib.rs — the entire crate (single file)

## Local commands
cd core && cargo build -p urace-conformance -j1
cd core && cargo test --lib -p urace-conformance -j1

## Pitfalls
- Never introduce a dep on any URACE runtime crate here. Domain harness crates (C2–C5) depend inward on this one, not the other way.
- `payload` is opaque `serde_json::Value` — do not parse it here. Harness implementors own interpretation.
- Vector ids must stay globally unique inside a set; duplicates error at load time.
- `FORMAT_VERSION = 1`. Bumping it must be paired with a loader migration path, not a flag flip.
