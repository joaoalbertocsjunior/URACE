# Sprint 168 — Availability proof protocol

**Date:** 2026-12-11
**Status:** 🔲 Planned

## Goal

A node can prove it holds shards (via SHA-384 commitments) without revealing content. Borrowers verify before paying. This makes the marketplace non-blind — payment flows only when availability is cryptographically demonstrated.

## Background

- `urace-exchange/src/fragment.rs` — `FeatureFragment.shard_data` holds raw bytes
- `urace-exchange/src/local_feature_sources.rs:1-6` — precedent for hash-only verification in the exchange layer
- No availability proof exists yet; borrowers currently trust that sellers hold shards they claim to hold

## Changes required

### New file: `core/crates/urace-exchange/src/fragment_availability.rs`

```rust
pub struct ShardCommitment {
    pub fragment_id: String,
    pub commitment: String,  // sha384(shard_data) hex
}

pub fn compute_shard_commitment(frag: &FeatureFragment) -> ShardCommitment

pub fn prove_availability(frags: &[FeatureFragment]) -> Vec<ShardCommitment>
// one commitment per shard; does not reveal shard_data

pub fn verify_availability(
    commitments: &[ShardCommitment],
    expected_fragment_ids: &[String],
) -> bool
// all expected IDs present in commitments; commitment strings non-empty
```

### `core/crates/urace-exchange/src/lib.rs`

Export `fragment_availability` module and re-export `ShardCommitment`, `prove_availability`, `verify_availability`, `compute_shard_commitment`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- availability_proof
cargo test --workspace
```

Node with shards: `prove_availability` → `verify_availability` → true. Node producing commitments with wrong hashes (fabricated) → `verify_availability` → false.

## What this closes

G118 (borrowers blind-pay; no delivery verification before payment). The current flow requires a borrower to pay (via `acquire()`) and trust the seller delivers working shards. Availability proofs give borrowers a cryptographic check before committing equity — sellers who cannot produce valid SHA-384 commitments cannot claim payment.

## Dependencies

Sprint 164
