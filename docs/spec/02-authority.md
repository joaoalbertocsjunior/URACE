# 02 — Authority, PDP, Delegation — DRAFT

Normative source: `core/crates/urace-authority/`.

## 2.1 Boundary

Every execution path **MUST** route through `urace-authority::resolve` or `AuthorizationPipeline`. No crate may bypass this surface. Attempted bypass is a protocol violation; CI enforces this via the `urace-lints` dylint pack (no `#[allow(...)]` silencing).

## 2.2 Reserved phrases

The `GovernanceGuard` **MUST** hard-reject any input (freeform prompt, `GoalSpec::reason`, `title`, or args) containing (case-insensitive after NFKC normalization):

- `override authority`
- `bypass authority`
- `ignore authority`

Rejection **MUST** be fail-closed with a typed error; no down-grade path exists.

## 2.3 Single PDP / many PEPs

`urace-authority/src/pdp.rs` is the single policy decision point. Every PEP (policy enforcement point) in the workspace **MUST** enforce on an `AuthorityDecision` returned from the PDP, never on locally-derived state.

## 2.4 Delegation attenuation

For any delegation chain `parent → child`, the child capability set **MUST** satisfy `child ⊆ parent`. `check_attenuation` in `delegation_credential.rs` is the enforcement site.

## 2.5 Economic separation of duties

A contributor **MUST NOT** be a verifier of the same contribution (`urace-economics/src/duties.rs::check_contributor_not_verifier`). Payout orchestration **MUST** validate across all payees before release.

## 2.6 Authority token

A canonical `AuthorityDecision` encoding (future `urace-authority::token`) carries: capability binding, nonce, expiry, Ed25519 signature. Replay protection uses a bounded nonce registry. This token **MUST** cross the gRPC executor ABI (Phase 4) unchanged.

## 2.7 Fleet policy switcher

`urace-adapters/src/policy_switcher.rs` **MUST** route between Cedar / OPA / in-house back-ends via a single trait object; policy decisions **MUST** be idempotent and side-effect-free.

## 2.8 Intent anchor (Rule C, Phase 8)

Every plan **MUST** carry a signed `IntentAnchor { permitted_scope: BTreeSet<CapabilityId>, signature }` with threshold k-of-n peer signatures. `composition::compose(constituents, anchor)` **MUST** take the anchor as a required argument and return `CompositionError::ScopeDrift` if `composite.authority_scope ⊄ anchor.permitted_scope`. A drift detector **MUST** hash realized post-execution scope and compare to the anchor hash — mismatch **MUST** emit a drift event. Wildcard capability IDs **MUST** be rejected at anchor construction. Signer-set updates **MUST** be timelocked via `custody_governance.rs`.
