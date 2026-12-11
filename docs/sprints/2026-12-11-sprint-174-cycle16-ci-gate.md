# Sprint 174 — CI gates

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

Fragment/set layer tests in the release gate. Without CI gates, regressions in the security model go undetected between sprints.

## Background

- `.github/workflows/release-gate.yml` — existing gate structure; cycle gates added at Sprints 127, 132, 140, 147, 153
- Sprint 173 creates `feature_economy_adversarial.rs`
- Sprints 164–168 create `urace-exchange` tests covering fragment, borrow_gated, reconstruction_prevention, availability_proof
- Sprints 169–171 create set_composition, set_equity, set_borrow_flow tests

## Changes required

### `.github/workflows/release-gate.yml`

Add jobs:

```yaml
feature-fragment-proof:
  name: Fragment encoding, borrow gate, reconstruction prevention, availability proof
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo test -p urace-exchange -- fragment borrow_gated reconstruction_prevention availability_proof
  timeout-minutes: 5

feature-set-composition:
  name: Set composition, equity model, borrow flow
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo test -p urace-exchange -- set_composition set_equity set_borrow_flow
  timeout-minutes: 5

feature-adversarial:
  name: Feature economy adversarial tests
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo test -p urace --test feature_economy_adversarial
  timeout-minutes: 5

cycle-16-gate:
  name: Cycle 16 gate
  needs:
    - feature-fragment-proof
    - feature-set-composition
    - feature-adversarial
    - cycle-12-gate
  runs-on: ubuntu-latest
  steps:
    - run: echo "Cycle 16 complete"
```

## Acceptance criteria

```sh
cargo test -p urace-exchange -- fragment
cargo test -p urace --test feature_economy_adversarial
```

Release gate YAML valid (parses without error). All new jobs green.

## What this closes

G124 (no CI coverage for fragment/set layer). Features with no CI gates can silently regress in a later sprint. The cycle gate pattern (established at Sprint 127) ensures that any PR breaking fragment/set invariants fails the gate before merge.

## Dependencies

Sprints 164–173
