# Wire schemas — Phase 4a landed

The normative wire schemas. `.proto` files are authoritative; Rust code generated via `tonic-build` MUST match the semantic contract described in the referenced spec clauses.

Landed files:

- `executor.proto` — Phase 4a; `TaskSpec`, `ExecutorResult`, `AuditMode` (via `TaskSpec.audit_mode`), `AuthorityToken`, `CapabilityProfile`. Rule B (no key/secret/nonce fields) + Rule D (audit_mode suppresses side effects).
- `authority_token.proto` — Phase 4a; canonical `AuthorityDecision` wire shape. See clause 2.6.
- `bridge.proto` — Phase 6 code already landed; wire shape published Phase 4a. See clauses 3.3 (Rule A Bridge) and 3.4 (Rule E MetaLogicEnvelope).
- `payout_split.proto` — Phase 7 code already landed; wire shape published Phase 4a. See clause 4.19 (Rule F multi-party payout).

Planned follow-ups:

- `intent_anchor.proto` — Phase 8; `IntentAnchor` wire shape (clause 2.8).

Every schema **MUST**:

1. Carry a `version: uint32` field on every top-level message.
2. Pass the `wire_schema_tests` build-time lint (Rule B name denylist, required-field presence, version field present).
3. Be documented with a reference back to its spec clause.
