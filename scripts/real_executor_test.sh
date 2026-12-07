#!/usr/bin/env bash
# Real executor integration test.
#
# Proves the full plan → real OpenHands executor → real output path on a local machine.
# Not in CI — this is the human-runnable proof that URACE's improvement loop works with
# real infrastructure.
#
# Requirements:
#   - ANTHROPIC_API_KEY set
#   - URACE_OPENHANDS_URL set (default: http://localhost:3000)
#   - OpenHands running: docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest
#   - URACE binary built: cargo build --release (from core/)
#
# Usage:
#   bash scripts/real_executor_test.sh [path/to/repo]

set -euo pipefail

REPO_PATH="${1:-examples/demo-repo}"
OPENHANDS_URL="${URACE_OPENHANDS_URL:-http://localhost:3000}"
STATE_DIR="$(pwd)/.real_executor_test_state"
BINARY="./core/target/release/urace"

# ── preflight checks ──────────────────────────────────────────────────────────

if [[ -z "${ANTHROPIC_API_KEY:-}" ]]; then
  echo "[error] ANTHROPIC_API_KEY not set" >&2
  echo "        Export your Anthropic API key: export ANTHROPIC_API_KEY=sk-ant-..." >&2
  exit 1
fi

if [[ ! -f "${BINARY}" ]]; then
  echo "[error] urace binary not found at ${BINARY}" >&2
  echo "        Build it first: cd core && cargo build --release" >&2
  exit 1
fi

if [[ ! -d "${REPO_PATH}" ]]; then
  echo "[error] target repo not found at ${REPO_PATH}" >&2
  exit 1
fi

if ! curl -sf "${OPENHANDS_URL}/health" > /dev/null 2>&1; then
  echo "[error] OpenHands not reachable at ${OPENHANDS_URL}" >&2
  echo "        Start OpenHands:" >&2
  echo "        docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest" >&2
  exit 1
fi

echo "[ok] OpenHands reachable at ${OPENHANDS_URL}"
echo "[ok] ANTHROPIC_API_KEY set"
echo "[ok] Target repo: ${REPO_PATH}"
echo ""

# ── init ─────────────────────────────────────────────────────────────────────

rm -rf "${STATE_DIR}"
mkdir -p "${STATE_DIR}"

"${BINARY}" --root "${STATE_DIR}" init \
  --executor-url "${OPENHANDS_URL}" \
  --non-interactive

echo "[ok] init complete"

# Register the target repo as a directory source.
REPO_ABS="$(cd "${REPO_PATH}" && pwd)"
"${BINARY}" --root "${STATE_DIR}" source add \
  --kind directory \
  --id demo-src \
  --set "path=${REPO_ABS}"

echo "[ok] source registered: ${REPO_ABS}"
echo ""

# ── run ───────────────────────────────────────────────────────────────────────

echo "Running 3 cycles against real executor..."
"${BINARY}" --root "${STATE_DIR}" run \
  --cycles 3 \
  --openhands-url "${OPENHANDS_URL}"

# ── assertions ────────────────────────────────────────────────────────────────

echo ""
echo "=== Real executor test results ==="

CREDIT_JOURNAL="${STATE_DIR}/state/credit_journal.jsonl"
FEATURE_INDEX="${STATE_DIR}/state/feature_index.jsonl"

MINT_COUNT=0
FEATURE_COUNT=0

if [[ -f "${CREDIT_JOURNAL}" ]]; then
  MINT_COUNT=$(grep -c '"mint"' "${CREDIT_JOURNAL}" || true)
fi
if [[ -f "${FEATURE_INDEX}" ]]; then
  FEATURE_COUNT=$(wc -l < "${FEATURE_INDEX}" || true)
fi

echo "  UCR mints recorded:    ${MINT_COUNT}"
echo "  Features indexed:      ${FEATURE_COUNT}"

if [[ "${MINT_COUNT}" -ge 1 ]]; then
  echo "  [ok] UCR minted — improvement loop completed successfully"
else
  echo "  [warn] No UCR minted — check quality_threshold and goal configuration"
fi

if [[ "${FEATURE_COUNT}" -ge 1 ]]; then
  echo "  [ok] Feature indexed — asset registry populated for future cache hits"
fi

echo ""
echo "Full status:"
"${BINARY}" --root "${STATE_DIR}" status --full
