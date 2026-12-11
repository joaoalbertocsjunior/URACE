#!/usr/bin/env bash
# Real executor integration test suite — Cycle 12.
#
# Runs all four Cycle 12 integration tests against a real OpenHands executor and
# prints a pass/fail summary.  Run after building the workspace and starting OpenHands.
#
# Requirements:
#   - OPENHANDS_URL set (e.g. http://localhost:3000)
#   - ANTHROPIC_API_KEY set
#   - OpenHands running: docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest
#   - Workspace built: cd core && cargo build
#
# Usage:
#   OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
#     bash scripts/real_executor_test.sh

set -uo pipefail

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

# ── prerequisite checks ───────────────────────────────────────────────────────

if [[ -z "${OPENHANDS_URL:-}" ]]; then
  echo -e "${RED}ERROR: OPENHANDS_URL is not set${NC}" >&2
  echo "       Export the URL of your OpenHands instance:" >&2
  echo "       export OPENHANDS_URL=http://localhost:3000" >&2
  exit 1
fi

if [[ -z "${ANTHROPIC_API_KEY:-}" ]]; then
  echo -e "${RED}ERROR: ANTHROPIC_API_KEY is not set${NC}" >&2
  echo "       Export your Anthropic API key: export ANTHROPIC_API_KEY=sk-ant-..." >&2
  exit 1
fi

echo -e "${GREEN}[ok]${NC} OPENHANDS_URL=${OPENHANDS_URL}"
echo -e "${GREEN}[ok]${NC} ANTHROPIC_API_KEY set"
echo ""

# ── test runner ───────────────────────────────────────────────────────────────

PASS=0
FAIL=0
TEST_RESULTS=""

run_test() {
  local name="$1"
  local filter="$2"
  local extra_flags="${3:-}"
  local log="/tmp/urace_${name}.log"

  echo "--- ${name} ---"
  # shellcheck disable=SC2086
  if (cd core && cargo test -p urace --test openhands_real "${filter}" -- ${extra_flags} 2>&1 | tee "${log}"); then
    PASS=$((PASS + 1))
    TEST_RESULTS="${TEST_RESULTS}\n  ${GREEN}PASS${NC}  ${name}"
    echo ""
  else
    FAIL=$((FAIL + 1))
    TEST_RESULTS="${TEST_RESULTS}\n  ${RED}FAIL${NC}  ${name}  (log: ${log})"
    echo ""
  fi
}

# Test 1: goal dispatch — requires live executor (marked #[ignore])
run_test "openhands_real_integration_goal_dispatch" \
  "openhands_real_integration_goal_dispatch" \
  "--ignored"

# Test 2: quality score — always runs (synthetic diff, no live executor needed)
run_test "openhands_real_quality_score_code_change" \
  "openhands_real_quality_score_code_change"

# Test 3: requeue state machine — always runs (no live executor needed)
run_test "openhands_real_requeue_below_quality_threshold" \
  "openhands_real_requeue_below_quality_threshold"

# Test 4: UCR mint on acceptance — always runs (no live executor needed)
run_test "openhands_real_ucr_mint_on_acceptance" \
  "openhands_real_ucr_mint_on_acceptance"

# ── summary ───────────────────────────────────────────────────────────────────

echo "========================================"
echo " Cycle 12 real executor test summary"
echo "========================================"
echo -e "${TEST_RESULTS}"
echo ""
echo -e "  Passed: ${GREEN}${PASS}${NC}   Failed: ${RED}${FAIL}${NC}"
echo ""

if [[ "${FAIL}" -gt 0 ]]; then
  echo -e "${RED}FAIL — ${FAIL} test(s) did not pass${NC}" >&2
  exit 1
fi

echo -e "${GREEN}PASS — all ${PASS} tests passed${NC}"
