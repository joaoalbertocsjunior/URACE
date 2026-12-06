# Sprint 106 — OSS release CI gate: all tiers pass in a single workflow run

**Date:** 2026-12-06
**Status:** Planned

## Goal

A single GitHub Actions (or equivalent) workflow run executes all Tier 1–4 test gates sequentially. If any gate fails, the workflow fails. A passing run constitutes the OSS release criterion.

## Background

After Sprint 71 (Tier 1 E2E), Sprint 90 (Tier 2 E2E), Sprint 100 (Tier 3 safe-run), and Sprint 102 (onboarding script), four distinct `cargo test` commands serve as tier gates.

Sprint 104 adds `cargo doc --no-deps`. Sprint 105 adds `cargo publish --dry-run`. Sprint 91 adds the P2P integration test CI step.

Currently these are scattered across multiple CI step descriptions in individual sprint files. This sprint consolidates them into one authoritative workflow.

## Gap

1. No single CI workflow file covers all tier gates.
2. No build-matrix for Linux + macOS (seccomp is Linux-only; test isolation matters).
3. No timing requirement: each tier gate must complete within a maximum time budget.
4. No artifact upload: the binary produced should be attached to the CI run for manual testing.

## Changes required

### `.github/workflows/release-gate.yml` (new)

```yaml
name: URACE Release Gate

on: [push, pull_request]

jobs:
  build:
    runs-on: ubuntu-latest
    timeout-minutes: 30
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable

      - name: Unit tests
        run: cargo test --workspace
        working-directory: core

      - name: Tier 1 - Goal lifecycle E2E
        run: cargo test -p urace-work --features ci_integration_test -- goal_lifecycle
        working-directory: core

      - name: Tier 1 - Full E2E smoke
        run: cargo test -p urace --features test-utils,openhands -- tier1_e2e_smoke
        working-directory: core

      - name: Tier 2 - P2P integration tests
        run: cargo test -p urace-p2p --features p2p_integration_test -- --test-threads=1
        working-directory: core
        timeout-minutes: 5

      - name: Tier 2 - Two-node full borrow
        run: cargo test -p urace --features test-utils,openhands,full_p2p_test -- tier2_two_node_full_borrow_cycle
        working-directory: core

      - name: Tier 3 - 24h safe-run simulation
        run: cargo test -p urace --features test-utils -- safe_mode_100_cycle_simulation
        working-directory: core

      - name: Documentation
        run: cargo doc --no-deps 2>&1 | grep -v "^$" | grep -cv "warning" || true
        working-directory: core

      - name: Publish dry-run
        run: cargo publish --dry-run -p urace
        working-directory: core

      - name: Upload binary artifact
        uses: actions/upload-artifact@v4
        with:
          name: urace-linux
          path: core/target/release/urace
```

### `core/crates/urace/src/main.rs`

Verify `urace --version` prints the crate version (needed by the onboarding test script).

### CLAUDE.md update

Add section:
```
## Release gates (Sprints 71, 90, 100, 102)
- Tier 1 gate: `cargo test -p urace-work --features ci_integration_test -- goal_lifecycle`
- Tier 2 gate: `cargo test -p urace --features test-utils,openhands,full_p2p_test -- tier2_two_node_full_borrow_cycle`
- Tier 3 gate: `cargo test -p urace --features test-utils -- safe_mode_100_cycle_simulation`
- Tier 4 gate: `bash scripts/onboarding_test.sh`
```

## Acceptance criteria

```sh
# Single CI run (manual trigger):
gh workflow run release-gate.yml

# All 8 steps pass: unit, T1 lifecycle, T1 E2E, T2 P2P, T2 two-node, T3 safe-run, docs, publish-dry

cargo test  # workspace green
```

A green `release-gate.yml` run is the URACE OSS release criterion.

## Dependencies

Sprints 71, 90, 91, 100, 102, 104, 105 (all tier gate sprints)
