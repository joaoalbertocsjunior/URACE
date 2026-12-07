#!/usr/bin/env bash
# URACE demo — shows the recursive improvement loop in action.
#
# Two runs against examples/demo-repo:
#   Run 1: goals planned, tasks executed, features indexed.
#   Run 2: same tasks served from local cache at zero cost.
#
# No real API key needed by default — uses stub planner + NativeBootstrapExecutor.
# Set ANTHROPIC_API_KEY to enable the Claude planner and UCR minting.
#
# Usage: bash scripts/demo.sh

set -euo pipefail

DEMO_REPO="$(pwd)/examples/demo-repo"
STATE_DIR="/tmp/urace-demo-$$"
BINARY=""

# Prefer release binary; fall back to debug.
if [[ -f "./core/target/release/urace" ]]; then
  BINARY="./core/target/release/urace"
elif [[ -f "./core/target/debug/urace" ]]; then
  BINARY="./core/target/debug/urace"
else
  echo "Building URACE (debug)..."
  (cd core && cargo build -p urace -q)
  BINARY="./core/target/debug/urace"
fi

if [[ ! -d "${DEMO_REPO}" ]]; then
  echo "[error] Demo repo not found at ${DEMO_REPO}" >&2
  echo "        Run from the URACE repo root." >&2
  exit 1
fi

mkdir -p "${STATE_DIR}"
trap "rm -rf ${STATE_DIR}" EXIT

AI_MODE="stub (no API key)"
if [[ -n "${ANTHROPIC_API_KEY:-}" ]]; then
  AI_MODE="real (Claude — UCR minting enabled)"
fi

echo "=== URACE Demo ==="
echo "  Binary:   ${BINARY}"
echo "  Repo:     ${DEMO_REPO}"
echo "  Mode:     ${AI_MODE}"
echo ""

# ── init ──────────────────────────────────────────────────────────────────────

"${BINARY}" --root "${STATE_DIR}" init --non-interactive --safe 2>/dev/null || true

# Register demo-repo as a directory source.
"${BINARY}" --root "${STATE_DIR}" source add \
  --kind directory \
  --id demo-src \
  --set "path=${DEMO_REPO}" 2>/dev/null || true

echo "── Run 1: first pass (no cache) ──────────────────────────────"
"${BINARY}" --root "${STATE_DIR}" run --cycles 2 --safe 2>&1 \
  | grep -E "(cycle|completed|mint|CacheHit|cache.hit|task|UCR|Error)" \
  | head -30 || true
echo ""

echo "── Run 2: second pass (cache should serve previous results) ──"
"${BINARY}" --root "${STATE_DIR}" run --cycles 2 --safe 2>&1 \
  | grep -E "(cycle|completed|mint|CacheHit|cache.hit|task|UCR|Error)" \
  | head -30 || true
echo ""

echo "── Results ──────────────────────────────────────────────────"

CREDIT_JOURNAL="${STATE_DIR}/state/credit_journal.jsonl"
FEATURE_INDEX="${STATE_DIR}/state/feature_index.jsonl"
SAVINGS_FILE="${STATE_DIR}/state/savings_history.jsonl"

MINT_COUNT=0
FEATURE_COUNT=0
CACHE_HITS=0
TOTAL_CALLS=0

[[ -f "${CREDIT_JOURNAL}" ]] && MINT_COUNT=$(grep -c '"mint"' "${CREDIT_JOURNAL}" 2>/dev/null || echo 0)
[[ -f "${FEATURE_INDEX}" ]] && FEATURE_COUNT=$(wc -l < "${FEATURE_INDEX}" 2>/dev/null || echo 0)
if [[ -f "${SAVINGS_FILE}" ]]; then
  TOTAL_CALLS=$(wc -l < "${SAVINGS_FILE}" 2>/dev/null || echo 0)
  CACHE_HITS=$(grep -c '"cache_hit":true' "${SAVINGS_FILE}" 2>/dev/null || echo 0)
fi

echo "  UCR mints recorded:    ${MINT_COUNT}"
echo "  Features in cache:     ${FEATURE_COUNT}"
echo "  Cache hits (free):     ${CACHE_HITS} / ${TOTAL_CALLS} calls"
echo ""

if [[ "${MINT_COUNT}" -ge 1 ]]; then
  echo "  [ok] URACE improved the demo repo and earned UCR."
elif [[ -n "${ANTHROPIC_API_KEY:-}" ]]; then
  echo "  [info] No UCR minted — quality threshold not met. Try lowering quality_threshold in .urace/goals.toml"
else
  echo "  [info] Stub mode: UCR minting requires ANTHROPIC_API_KEY."
  echo "         Re-run with: ANTHROPIC_API_KEY=sk-ant-... bash scripts/demo.sh"
fi

if [[ "${CACHE_HITS}" -ge 1 ]]; then
  echo "  [ok] Run 2 served ${CACHE_HITS} task(s) from cache at zero executor cost."
fi

echo ""
echo "Full status:"
"${BINARY}" --root "${STATE_DIR}" status --full
