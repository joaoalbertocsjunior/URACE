# urace-authority

## Role
§62z authority gate + Ed25519-signed fleet policy with monotonic generation and DHT propagation. Houses PDP (authorization pipeline), PEPs, delegation credentials, revocation, roles, and governance guard.

## Entry points
- src/lib.rs — module surface and public API
- src/authority.rs — `resolve()` / `resolve_with_budget()` entry points
- src/governance_guard.rs — reserved-phrase rejection + §62z checks
- src/pdp.rs — `AuthorizationPipeline` (single decision point)
- src/pep.rs — policy enforcement points at trust boundaries
- src/delegation_credential.rs — `check_attenuation` (child ⊆ parent)
- src/fleet_policy.rs — Ed25519-signed, monotonic-generation fleet policy
- src/revocation.rs, src/roles.rs, src/policy_store.rs, src/dsse.rs, src/message_envelope.rs

## Local commands
cd core && cargo build -p urace-authority -j1
cd core && cargo test --lib -p urace-authority -j1

## Owned invariants
- Authority boundary: all execution paths go through `urace-authority`; reserved phrases (`override authority`, `bypass authority`, `ignore authority`) trigger rejection at `GovernanceGuard`. Never route around `resolve()` / `resolve_with_budget()`.
- PDP/PEP boundary: all operations pass through `AuthorizationPipeline` in `pdp.rs`; PEPs enforce at every trust boundary (Wave 4).
- Delegation attenuation: `child ⊆ parent` enforced in `delegation_credential.rs::check_attenuation`. Never grant a child capability absent from the parent (Wave 7).

## Pitfalls
- Never add a new "fast path" that skips `AuthorizationPipeline`; the PEPs assume all decisions flow through it.
- Reserved phrases list in `governance_guard.rs` is normative; do not add alternate spellings as "fixes".
- Fleet-policy generation counter is monotonic; never rewind — handle rollback via a new higher generation.
- Delegation attenuation checks are structural; adding a new capability field requires updating `check_attenuation`.
