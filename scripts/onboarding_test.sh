#!/usr/bin/env bash
# Verifies the 10-minute onboarding sequence end-to-end:
#   init → run 2 cycles → status → balance
# Requires a built binary; set URACE_BIN to override.
set -euo pipefail

URACE_BIN="${URACE_BIN:-cargo run --manifest-path "$(dirname "$0")/../core/Cargo.toml" -p urace --}"
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-sk-test-invalid}"
TMPDIR="$(mktemp -d)"
export URACE_ROOT="$TMPDIR"
trap 'rm -rf "$TMPDIR"' EXIT

run_urace() {
    # shellcheck disable=SC2086
    $URACE_BIN --root "$URACE_ROOT" "$@"
}

echo "=== Onboarding test ==="
echo "URACE_ROOT=$URACE_ROOT"

# 1. Init (non-interactive, safe mode)
echo "--- Step 1: init"
run_urace init --non-interactive --safe 2>&1 | tee /tmp/urace_init.log
grep -q "Config written" /tmp/urace_init.log || { echo "FAIL: init did not print 'Config written'"; exit 1; }
echo "PASS: init"

# 2. Run 2 cycles
echo "--- Step 2: run --cycles 2"
run_urace run --cycles 2 2>&1 | tee /tmp/urace_run.log
grep -qi "cycle" /tmp/urace_run.log || { echo "FAIL: run output did not mention 'cycle'"; exit 1; }
echo "PASS: run"

# 3. Status — cycle_count >= 2
echo "--- Step 3: status --json"
run_urace status --json 2>&1 | tee /tmp/urace_status.json
python3 -c "
import sys, json
with open('/tmp/urace_status.json') as f:
    d = json.load(f)
cc = d.get('cycle_count', 0)
assert cc >= 2, f'cycle_count={cc} < 2'
print(f'  cycle_count={cc}')
" || { echo "FAIL: status did not show cycle_count >= 2"; exit 1; }
echo "PASS: status"

# 4. Balance shows UCR
echo "--- Step 4: balance"
run_urace balance 2>&1 | tee /tmp/urace_balance.log
grep -qi "UCR" /tmp/urace_balance.log || { echo "FAIL: balance output did not mention 'UCR'"; exit 1; }
echo "PASS: balance"

echo ""
echo "=== Onboarding test: ALL PASS ==="
