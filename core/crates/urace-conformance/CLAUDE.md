# urace-conformance

## Role
Conformance test-vector harness. No business logic — only `Vector`, `VectorSet`, `Verdict`, `Report`, `Harness` trait, and `run_set`.

## Entry points
- src/lib.rs — harness types + `load_set` / `load_dir` / `run_set` / `run_suite`
- src/spec_version.rs — Phase 11: `read_spec_status` + `canonical_hash` + `verify_canonical_hash`; `PINNED_CANONICAL_HASH` is `None` until CSL 1.0 governance sign-off

## Local commands
cd core && cargo build -p urace-conformance -j1
cd core && cargo test --lib -p urace-conformance -j1

## Vector sets on disk
- `vectors/authority/authority.json` — reserved-phrase + guard vectors
- `vectors/composition/composition.json` — authority-amplification vectors
- `vectors/delegation/` — attenuation vectors
- `vectors/economy_scope/` — economy-scope split vectors
- `vectors/drift/drift.json` — Drift #J bonded-market vectors (Drift #J)

## Pitfalls
- Never introduce a dep on any URACE runtime crate here. Domain harness crates (C2–C5) depend inward on this one, not the other way.
- `payload` is opaque `serde_json::Value` — do not parse it here. Harness implementors own interpretation.
- Vector ids must stay globally unique inside a set; duplicates error at load time.
- `FORMAT_VERSION = 1`. Bumping it must be paired with a loader migration path, not a flag flip.
