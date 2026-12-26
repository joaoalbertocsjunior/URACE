# urace-audit

## Role
Append-only audit trail: event kinds, audit ledger, chain integrity verification, governance and spec audit facets.

## Entry points
- src/lib.rs — exports.
- src/audit_kinds.rs — enum of audited event kinds.
- src/audit_ledger.rs — append-only audit ledger.
- src/chain_integrity.rs — HMAC chain verification.
- src/governance_audit.rs, src/spec_audit.rs — domain-specific audit surfaces.

## Local commands
cd core && cargo build -p urace-audit -j1
cd core && cargo test --lib -p urace-audit -j1

## Pitfalls
- Audit ledger is append-only; never provide a path that rewrites prior entries.
- Chain integrity relies on urace-ledger's HMAC chain; break it and replay fails.
- Audit-types shape lives in urace-audit-types — add new kinds there, not inline.
