# urace-work

## Role
Work market and matching: planners, capability tokens, skill-match, commit-reveal, escrow guard, price history, purchase settlement, work-market RPC.

## Entry points
- src/lib.rs — module surface
- src/planner.rs, src/any_planner.rs, src/codex_planner.rs — planners
- src/work_market.rs, src/work_market_rpc.rs, src/matching.rs — market + matching
- src/capability.rs, src/capability_token.rs, src/skill_match.rs — capability layer
- src/commit_reveal.rs, src/escrow_guard.rs, src/purchase_settlement.rs, src/receipt.rs — exchange safety
- src/composition_engine.rs, src/implementation_sequence.rs, src/gap_detector.rs — work decomposition
- src/price_history.rs, src/task_rate.rs, src/work_policy.rs — pricing

## Local commands
cd core && cargo build -p urace-work -j1
cd core && cargo test --lib -p urace-work -j1

## Owned invariants
- D6 work-market bid scope invariant: `WorkMarket::submit_bid` returns `WorkError::ScopeMismatch` when `bid.economy_scope != task.economy_scope` — cross-scope bids are auto-declined before rate-limit / dedup checks.
- D1 scope-escrow invariant: `scope_escrow::ScopeEscrowGate` denies `MetaOnly → anything` escrow openings and refunds `Required → MetaOnly` asset-scope flips.

## Pitfalls
- Commit-reveal path (`commit_reveal.rs` + `escrow_guard.rs`) must not be shortcut by "trusted" peers.
- Two gap detectors exist (`urace-exchange` and here) — this one is work-sequencing scope, not feature-market scope.
- `work_market_rpc.rs` and `work_market.rs` share types; keep message schemas in sync.
