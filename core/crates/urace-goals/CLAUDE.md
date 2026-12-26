# urace-goals

## Role
Goal tracking and value-discovery pipeline: intent parsing, auto-goals, outcome mining, value trajectory, work prioritization, analytics and telemetry.

## Entry points
- src/lib.rs — module surface
- src/goal.rs, src/product_goal.rs, src/goal_selector.rs, src/goal_learner.rs — goal model and selection
- src/intent_parser.rs, src/claude_intent_parser.rs — user intent → goal
- src/auto_goals.rs, src/value_discovery.rs, src/value_trajectory.rs, src/outcome_miner.rs — autogen + value signals
- src/work_prioritizer.rs, src/cost_pacer.rs — scheduling + cost pacing
- src/analytics.rs, src/telemetry.rs, src/decision_feedback.rs — feedback loop

## Local commands
cd core && cargo build -p urace-goals -j1
cd core && cargo test --lib -p urace-goals -j1

## Owned invariants
None owned at root-CLAUDE.md invariant level.

## Pitfalls
- Two intent parsers (`intent_parser.rs` generic, `claude_intent_parser.rs` Claude-specific) — route new parsers behind the generic trait, not inline.
- `pipeline_tests.rs` is an in-crate integration harness, not a unit-test module; do not rename it a `tests/` file without rewiring deps.
- Telemetry and analytics write via `urace-ledger`-style append logs; respect append-only semantics.
