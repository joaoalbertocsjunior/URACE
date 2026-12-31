# urace-lints

## Role
URACE custom lint pack (dylint cdylib). Enforces repo-local invariants at analysis time — e.g. `AuthorizationDecision::Allow` must stay inside `pdp`.

## Entry points
- src/lib.rs — `declare_dylint_library!()` entry + per-lint declarations

## Local commands
cd core && cargo build -p urace-lints -j1
cd core && cargo test --lib -p urace-lints -j1

## Owned invariants
- Lint registration happens via `dylint_linting::declare_dylint_library!()`; never re-implement the entry symbol.
- Lints encode normative invariants from root CLAUDE.md (authority boundary, mint gate, PDP/PEP boundary); keep this crate aligned when those invariants change.

## Pitfalls
- cdylib: rustc version compatibility matters — upgrades go through Phase 0c dep-upgrade backlog.
- Do not add runtime logic here; lints are AST-walking only.
- Never silence a URACE lint with `#[allow(...)]` at call sites — fix the structural violation.
