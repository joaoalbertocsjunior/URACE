# Sprint 147 — Cycle 12 release gate (Executor)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Lock Cycle 12 (Executor) with a CI gate that verifies result cache tests and marks all executor gaps as closed in `CLAUDE.md`.

## Background

Sprints 141–146 are not in `release-gate.yml`. Without a gate, any of them can regress silently. The env-gated OpenHands tests run only when secrets are present; the result cache unit tests run unconditionally.

## Changes required

### `.github/workflows/release-gate.yml`

Add `executor-proof` job after `settlement-proof`:

```yaml
executor-proof:
  name: Executor Cycle 12 Proof
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo build -p urace-executor --all-features
    - run: cargo test -p urace-executor --lib
    - run: cargo test -p urace --test executor_result_cache -- result_cache_avoids_duplicate_execution
    - run: test -x scripts/real_executor_test.sh
    - run: grep -q "Prerequisites" docs/REAL_EXECUTOR.md
    - run: grep -q "OpenHands" docs/REAL_EXECUTOR.md
```

### `CLAUDE.md`

Document gaps G94–G100 as closed: OpenHands real integration harness (Sprint 141), quality score validation (Sprint 142), requeue logic (Sprint 143), UCR mint verification (Sprint 144), test script upgrade (Sprint 145), result cache validation (Sprint 146), executor release gate (Sprint 147).

## Acceptance criteria

```sh
cargo build -p urace-executor --all-features
cargo test -p urace --test executor_result_cache -- result_cache_avoids_duplicate_execution
test -x scripts/real_executor_test.sh
grep -c "G100" CLAUDE.md
yamllint .github/workflows/release-gate.yml
```

## What this closes

Cycle 12 executor proofs have no CI gate. Sprints 141–146 are not in `release-gate.yml`. Without this sprint, the recursive improvement claim and the result cache cost savings claim are documented but unenforced — any future change to the executor or scorer could break them without CI detection.

## Dependencies

Sprint 146 (Result cache validation).
