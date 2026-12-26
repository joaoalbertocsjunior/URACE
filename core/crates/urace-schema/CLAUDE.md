# urace-schema

## Role
Schema validation, MIME policy, rule engine, and governance-proposal validators (commit-reveal vote, emergency vote, adaptive params, proposal expiry, spec hash).

## Entry points
- src/lib.rs — module exports; thin facade.
- src/validation.rs — core schema validation entry.
- src/rules.rs — rule engine.
- src/mime_policy.rs — MIME allow/deny policy.
- src/commit_reveal_vote.rs, src/emergency_vote.rs, src/governance_veto.rs — governance-proposal schema guards.
- src/spec_hash.rs, src/schema_export.rs, src/param_bounds.rs, src/compliance_export.rs — hashing and export helpers.

## Local commands
cd core && cargo build -p urace-schema -j1
cd core && cargo test --lib -p urace-schema -j1

## Pitfalls
- Depends only on urace-types; never pull governance or state crates in — keeps schema reusable from leaf validators.
- Uses regex-lite (not full regex); patterns must avoid backreferences and lookarounds.
- Compliance and schema exports are hash-stable: changing field order breaks spec_hash.
