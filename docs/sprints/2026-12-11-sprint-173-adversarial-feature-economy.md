# Sprint 173 — Adversarial tests

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

4 adversarial proofs that the fragment/set security model holds under attack. Without these, the layer is security-claimed but not security-tested.

## Background

- `urace/tests/security_audit.rs` — precedent adversarial test file (Sprint 160/G112): 3 tests, all `#[test]` not `#[tokio::test]`
- Sprint 167: `FragmentError::ThresholdNotMet`
- Sprint 166: `EquityError` on no-acquire path; `ReassemblyKey` requires valid HMAC
- Sprint 171: `SetBorrowError::AtomBorrowFailed` with rollback guarantee
- Sprint 168: `verify_availability()` spoofing test

## Changes required

### New file: `core/crates/urace/tests/feature_economy_adversarial.rs`

```rust
#[test]
fn reconstruct_without_equity()
// call reconstruct_atom_gated() with fabricated ReassemblyKey (wrong key_bytes)
// expect: FragmentError::InvalidKey

#[test]
fn partial_shard_reconstruction()
// acquire equity (get valid key), retrieve only threshold-1 shards
// call reconstruct_atom_gated() → FragmentError::ThresholdNotMet

#[test]
fn set_borrow_partial_failure()
// 2-atom set; second atom at max equity cap
// borrow_set() → SetBorrowError::AtomBorrowFailed
// verify first atom's equity was released (borrower balance unchanged)

#[test]
fn availability_proof_spoof()
// construct ShardCommitment with fabricated commitment string
// verify_availability() → false
```

## Acceptance criteria

```sh
cargo test -p urace --test feature_economy_adversarial
cargo test --workspace
```

All 4 tests pass.

## What this closes

G123 (fragment/set security model untested under adversarial conditions). Security properties that exist only in design documents and unit tests — not adversarial integration tests — are not properties; they are aspirations. Each test here maps one claimed security invariant to a concrete proof of enforcement.

## Dependencies

Sprints 166, 167, 168, 171
