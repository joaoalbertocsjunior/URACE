# urace-governance

## Role
vUCR voting escrow (Curve veToken adaptation), governance proposals, commit-reveal vote, constitutional rules, epoch anchor, peg/custody governance, emergency dispatch, reconciliation gateway.

## Entry points
- src/lib.rs — module exports; invariant notes in header.
- src/voting_escrow.rs — EscrowRegistry, CHECKPOINT_INTERVAL_EPOCHS, MAX/MIN_LOCK_EPOCHS.
- src/commit_reveal_vote.rs, src/constitutional.rs — proposal lifecycle.
- src/emergency_dispatch.rs — AUTO_PROPOSER_ID path for FreezeMinting.
- src/drift_proposal.rs — DriftBreakerLedger: per-epoch slash-rate watch feeding EmergencyDispatcher.
- src/epoch_anchor.rs — Bitcoin-block anchor with dead-man force-advance.
- src/custody_governance.rs, src/peg_governance.rs — signer-set and peg timelock.
- src/reconciliation.rs, src/peer_reconciliation.rs, src/peer_result.rs — reconciliation engine.
- src/accountability.rs, src/governance_dry_run.rs — accountability, dry-run.

## Local commands
cd core && cargo build -p urace-governance -j1
cd core && cargo test --lib -p urace-governance -j1

## Owned invariants
- Automatic emergency dispatch: treasury breaker trips emit `EmergencyProposal::FreezeMinting` under reserved `AUTO_PROPOSER_ID`; PDP restricts this proposer to `FreezeMinting` and `HaltProtocol` only. Owned by `urace-governance/src/emergency_dispatch.rs`.
- D7 freeze scope invariant: `emergency_dispatch::freeze_affects_scope(MetaOnly) == false` — `FreezeMinting` halts UCR mint path only; the free rail is unaffected.
- Epoch anchor: anchors on Bitcoin block height; dead-man force-advance after `max_wall_seconds_per_epoch` (default 14_400 s). Counters never regress. Owned by `urace-governance/src/epoch_anchor.rs`.
- Custody signer-set governance: hot-multisig signer changes require `peg_change_timelock_epochs` timelock; threshold ≤ signer count after every change. Owned by `urace-governance/src/custody_governance.rs`.
- Drift breaker invariant: `DriftBreakerLedger::record_epoch` is monotonic; `consecutive_epochs` hot epochs trip once (sticky) and feed `EmergencyDispatcher::on_breaker_trip` under `AUTO_PROPOSER_ID`. Owned by `urace-governance/src/drift_proposal.rs`.

## Pitfalls
- Locked UCR is non-transferable; each peer_id holds at most one escrow position.
- Voting power decays linearly — never read it stale across epoch boundary without recomputing.
- Epoch counters are monotonic; reject anything that would regress.
