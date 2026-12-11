# Sprint 151 — Peer reputation scoring calibrated from live round-trip data

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Wire `update_reputation_from_outcome()` in `ledger_reputation.rs` to the task completion and rejection paths in `work_dispatch.rs`. `urace status --network` shows the top-5 peers ordered by reputation score with their accept/reject ratio.

## Background

`urace-ledger/src/ledger_reputation.rs` (916 lines) has `bootstrap_reputation()` for new peers and `update_reputation_from_outcome()` for adjusting scores after a task result. `urace-p2p/src/peer_task_router.rs` selects peers by reputation score delta + capability filter. As of Sprint 120, the two are disconnected: scores are set at bootstrap and never updated from real outcomes.

With Cycle 9 live peers, task completion data is real. Each accepted or rejected task should increment the peer's reputation history so `peer_task_router.rs` selection improves over time.

## Changes required

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After a task completes successfully, call:

```rust
if let Some(ref rep_ledger) = ctx.reputation_ledger {
    rep_ledger.lock().unwrap()
        .update_reputation_from_outcome(&peer_id, true, score_delta);
}
```

On rejection or timeout, call with `accepted = false`.

### `core/crates/urace/src/cli/status.rs`

Extend `--network` output section:

```
Top peers by reputation:
  peer-abc  score=0.92  accepted=47  rejected=2
  peer-def  score=0.88  accepted=31  rejected=4
  ...
```

Query `reputation_ledger.top_n_peers(5)` — add this method if not present.

## Acceptance criteria

```sh
cargo test -p urace-ledger -- reputation_updates_from_task_outcome
cargo test -p urace -- status_network_shows_peer_reputation
cargo test --workspace
```

`reputation_updates_from_task_outcome`: runs dispatch with mock peer, completes task, asserts reputation score increased.
`status_network_shows_peer_reputation`: seeds reputation ledger with 3 peers, runs `status --network`, asserts all three appear in output.

## What this closes

Peer reputation scores in `ledger_reputation.rs` are computed but never updated from real borrow outcomes. The routing decision in `peer_task_router.rs` uses reputation scores that are static from the perspective of live execution. This sprint closes the feedback loop: a successful borrow increments the peer's reputation score; a failed borrow decrements it. Routing decisions become grounded in evidence.

## Dependencies

Sprints 121–127 (live peers and task outcomes), Sprint 86 (reputation score delta), Sprint 120
