# Sprint 183 — Cycle 17 CI gate

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Add Cycle 17 jobs to `.github/workflows/release-gate.yml` so that the intent, self-improvement, and economic feedback proofs are enforced on every push. Four new jobs: `intent-proof` (propose + decomposition tests), `self-improvement-proof` (outcome synthesis + failure mining + goal learning), `economic-feedback-proof` (savings/quality/equity tests), `cycle-17-gate` (requires all three to pass). All are timeout-bounded at 5 minutes. Update CLAUDE.md closed-gaps table for G126–G132.

## Background

- `.github/workflows/release-gate.yml` — existing CI gate; last updated in Sprint 174 for Cycle 16
- `CLAUDE.md` — closed-gaps table; G126–G132 not yet listed
- Tests from Sprints 176–182: `propose_intent`, `outcome_synthesis`, `failure_mining`, `goal_learning`, `economic_feedback`, `equity_goal_priority`

## Changes required

### `.github/workflows/release-gate.yml`

Add four jobs after the existing `cycle-16-gate` entry:

**`intent-proof`** (timeout 5 min):
```yaml
run: |
  cargo test -p urace --test propose_intent
```

**`self-improvement-proof`** (timeout 5 min, needs `intent-proof`):
```yaml
run: |
  cargo test -p urace --test outcome_synthesis
  cargo test -p urace --test failure_mining
  cargo test -p urace --test goal_learning
```

**`economic-feedback-proof`** (timeout 5 min, needs `self-improvement-proof`):
```yaml
run: |
  cargo test -p urace --test economic_feedback
  cargo test -p urace --test equity_goal_priority
  cargo test -p urace-work -- single_node_market_price_fallback
```

**`cycle-17-gate`** (needs `intent-proof`, `self-improvement-proof`, `economic-feedback-proof`):
```yaml
run: echo "Cycle 17 gate passed"
```

### `CLAUDE.md`

Add G126–G132 to the Closed gaps table with their sprint numbers and one-line closure descriptions. Each row follows the existing pattern: gap ID, location, closure description.

## Acceptance criteria

```sh
# All four new CI jobs pass in release-gate.yml:
# intent-proof, self-improvement-proof, economic-feedback-proof, cycle-17-gate
```

## What this closes

G133 — Cycle 17 is not in the CI release gate; the intent, self-improvement, and economic feedback proofs are not enforced on push.

## Dependencies

Sprints 176–182
