# Sprint 145 — Upgrade `scripts/real_executor_test.sh`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Enhance the real executor test script to verify prerequisites, run all four Cycle 12 integration tests, and produce a human-readable summary report.

## Background

`scripts/real_executor_test.sh` has a single test case. Operators need to run the full 4-test suite (goal dispatch, quality score, requeue, UCR mint) in one command before trusting URACE with a real repository. The script must check for `OPENHANDS_URL` and `ANTHROPIC_API_KEY`, run each test with `tee` to a log file, and print a pass/fail summary.

## Changes required

### `scripts/real_executor_test.sh` (upgrade)

Replace single test case with:

1. Prerequisite check: exit with colored error if `OPENHANDS_URL` or `ANTHROPIC_API_KEY` unset.
2. Run four tests in sequence, each with `cargo test -p urace --test openhands_real <filter> -- --ignored 2>&1 | tee /tmp/testN.log`.
3. Track pass/fail per test, accumulate in `TEST_RESULTS` string.
4. Print summary table after all tests complete.

Tests: `openhands_real_integration_goal_dispatch`, `openhands_real_quality_score_code_change`, `openhands_real_requeue_below_quality_threshold`, `openhands_real_ucr_mint_on_acceptance`.

## Acceptance criteria

```sh
# fails fast with clear error message
OPENHANDS_URL="" bash scripts/real_executor_test.sh 2>&1 | grep "ERROR.*OPENHANDS_URL"
# runs all 4 tests with real executor
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    bash scripts/real_executor_test.sh
# prints summary with pass/fail per test
```

## What this closes

`scripts/real_executor_test.sh` has a single test case. The 4-test suite adds: quality gate failure, requeue trigger, cache hit, and cost ceiling exit — all scenarios operators need before trusting URACE with a real repository. Without an upgraded script, operators must manually construct and run each test command.

## Dependencies

Sprints 141–144 (all four Cycle 12 tests must exist before the script can run them).
