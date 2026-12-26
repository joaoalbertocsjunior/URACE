# urace-audit-types

## Role
Boundary crate for audit event types. Provides `AuditKind` + `AuditEvent` without any ledger engine dependency. Emit-only crates depend on this instead of `urace-audit` / `urace-ledger`.

## Entry points
- src/lib.rs — module surface
- src/event.rs — `AuditEvent` struct + `new` / `with_target` / `with_scope`
- src/kinds.rs — `AuditKind` enum

## Local commands
cd core && cargo build -p urace-audit-types -j1
cd core && cargo test --lib -p urace-audit-types -j1

## Owned invariants
- D8 audit scope tag invariant: `AuditEvent::economy_scope` is `Option<EconomyScope>`, serialised with `skip_serializing_if = "Option::is_none"` and `serde(default)`. Legacy journal entries without the field remain deserialisable; new emitters tag via `AuditEvent::with_scope`.

## Pitfalls
- Do not depend on `urace-audit` or `urace-ledger` from here — this crate must stay lean.
- When adding new fields, preserve forward/backward-compat: use `serde(default)` and `skip_serializing_if` for optional fields.
