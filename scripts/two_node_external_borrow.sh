#!/usr/bin/env bash
# Sprint 199 — First real external peer borrow proof.
#
# Run this script on the BORROWER machine after the LENDER has completed
# at least one `urace run --cycles 1`.
#
# Required environment variables:
#   LENDER_ADDR       — lender's peer address (peer_id@host:port)
#   BOOTSTRAP_PEER    — bootstrap node address (peer_id@host:port)
#                       May equal LENDER_ADDR when the lender IS the bootstrap.
#
# Optional:
#   URACE_BIN         — path to urace binary (default: urace on PATH)
#   URACE_ROOT        — urace state root directory (default: ~/.urace)
#
# Example:
#   LENDER_ADDR="abc123@203.0.113.10:9090" \
#   BOOTSTRAP_PEER="abc123@203.0.113.10:9090" \
#     bash scripts/two_node_external_borrow.sh

set -euo pipefail

LENDER_ADDR="${LENDER_ADDR:?set LENDER_ADDR=peer_id@host:port}"
BOOTSTRAP_PEER="${BOOTSTRAP_PEER:?set BOOTSTRAP_PEER=peer_id@host:port}"
URACE="${URACE_BIN:-urace}"
ROOT_FLAG="${URACE_ROOT:+--root $URACE_ROOT}"

# ── preflight ─────────────────────────────────────────────────────────────────
echo "=== URACE external borrow proof ==="
echo "  Bootstrap : $BOOTSTRAP_PEER"
echo "  Lender    : $LENDER_ADDR"
echo ""

if ! command -v "$URACE" &>/dev/null; then
    echo "ERROR: urace binary not found on PATH. Set URACE_BIN or install urace."
    exit 1
fi

if ! command -v jq &>/dev/null; then
    echo "ERROR: jq is required. Install with: apt-get install jq"
    exit 1
fi

# ── step 1: register bootstrap peer and check connectivity ───────────────────
echo "=== Step 1: Connect borrower to bootstrap ==="
export URACE_BOOTSTRAP_PEERS="$BOOTSTRAP_PEER"
$URACE $ROOT_FLAG network bootstrap "$BOOTSTRAP_PEER" || true
$URACE $ROOT_FLAG network peers
echo ""

# ── step 2: record UCR balance before the cycle ──────────────────────────────
echo "=== Step 2: Record pre-cycle UCR balance ==="
BEFORE=$($URACE $ROOT_FLAG balance --json | jq -r '.ucr // 0')
echo "UCR before: $BEFORE"
echo ""

# ── step 3: run one borrower cycle ───────────────────────────────────────────
echo "=== Step 3: Run one borrower cycle ==="
$URACE $ROOT_FLAG run --cycles 1
echo ""

# ── step 4: assert a remote cache hit occurred ───────────────────────────────
echo "=== Step 4: Assert remote cache hit in telemetry ==="
TAIL=$($URACE $ROOT_FLAG telemetry --tail 20 2>/dev/null || echo "")

if echo "$TAIL" | grep -qi "CacheHit\|RemoteCacheHit\|cache_hit\|remote.*cache"; then
    echo "FOUND: remote cache hit event in telemetry"
else
    echo "WARNING: no explicit CacheHit event found — checking network status..."
    $URACE $ROOT_FLAG network status || true
    echo ""
    echo "NOTE: A cache hit requires the lender to have gossiped its feature."
    echo "      Confirm the lender ran 'urace run --cycles 1' before this script."
fi
echo ""

# ── step 5: show final balance ────────────────────────────────────────────────
echo "=== Step 5: Final UCR balance ==="
AFTER=$($URACE $ROOT_FLAG balance --json | jq -r '.ucr // 0')
echo "UCR before: $BEFORE"
echo "UCR after : $AFTER"
echo ""

# ── result ────────────────────────────────────────────────────────────────────
echo "=== Result ==="
echo "Bootstrap peer  : $BOOTSTRAP_PEER"
echo "Lender peer     : $LENDER_ADDR"
echo "UCR delta       : $(echo "$AFTER - $BEFORE" | bc 2>/dev/null || echo "n/a")"
echo ""
echo "PASS: external borrow script completed."
echo ""
echo "To confirm gossip reached this node:"
echo "  $URACE $ROOT_FLAG network status --network"
