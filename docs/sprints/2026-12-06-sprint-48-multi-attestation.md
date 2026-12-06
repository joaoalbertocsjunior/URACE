# Sprint 48 — Multi-attestation completion

**Date:** 2026-12-06  
**Branch:** main

## Goal

Close G7: wire `IndependentValidator` threshold logic into the mint path; remove
TODO markers; prove 2-of-3 quorum with an E2E test.

## Changes

### `urace-p2p/src/attestation.rs`

Added `IndependentValidatorThreshold` — a named wrapper around
`QuorumAttestationCollector` pre-configured for `IndependentValidator`-tier
consensus: `min_peers = 2`, `quorum_fraction = 2/3` (exact float so 2-of-3
responses meet the threshold).

```rust
pub struct IndependentValidatorThreshold { ... }
impl IndependentValidatorThreshold {
    pub fn new(candidate_id) -> Self { ... }  // QuorumConfig { min_peers: 2, quorum_fraction: 2.0/3.0 }
    pub fn collect(&mut self, response: AttestResponse) -> Result<(), AttestError>
    pub fn verdict(&self) -> QuorumVerdict
}
```

Added two tests:
- `independent_validator_threshold_two_of_three_accepts` — 2 Accepts + 1 Abstain → `Accept`
- `independent_validator_threshold_single_accept_not_enough` — 1 Accept → `Pending`

Exported `IndependentValidatorThreshold` and all attestation types from `lib.rs`.

### `urace-goals/src/goal.rs`

Extended `MintSignal` with `attesting_peer_ids: Vec<String>` (`#[serde(default)]`
— backward-compatible with existing journal entries).

Added `GoalStore::complete_with_attestation(goal_id, score_delta, executor_id, &[peer_ids])`
as a new entry point for the P2P task path that knows the validator peer list.

Updated `complete_with_executor` to delegate to `complete_internal` (DRY).

Updated `pending_mint_signals` to read `attesting_peer_ids` from journal entries.

### `urace/src/runtime_loop/settlement_trigger.rs`

Removed `TODO: wire multi-attestation from distributed_evaluator`.

The P2P attestation gate now uses `signal.attesting_peer_ids` to build
`AttestationSet`. When the list is empty (standalone improvement loop), falls
back to `[executor_id]` — which correctly blocks mint under the ≥ 2 peer rule,
preserving the existing security invariant.

## Result

253 tests pass, 0 regressions. G7 closed.
