#!/usr/bin/env bash
# Sprint 132: verify that refactored files stay within their line-count targets.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FAIL=0

check() {
    local file="$1"
    local max="$2"
    local actual
    actual=$(wc -l < "$REPO_ROOT/$file")
    if [ "$actual" -le "$max" ]; then
        printf "  OK   %-60s %d ≤ %d\n" "$file" "$actual" "$max"
    else
        printf "  FAIL %-60s %d > %d\n" "$file" "$actual" "$max"
        FAIL=1
    fi
}

exists() {
    local file="$1"
    if [ -f "$REPO_ROOT/$file" ]; then
        printf "  OK   %s exists\n" "$file"
    else
        printf "  FAIL %s does not exist\n" "$file"
        FAIL=1
    fi
}

echo "=== URACE file size gate ==="
echo ""
echo "Line count targets:"
check "core/crates/urace/src/runtime_loop/mod.rs"       1200
check "core/crates/urace/src/runtime_loop/work_dispatch.rs" 900
check "core/crates/urace/src/main.rs"                    400
echo ""
echo "Extracted modules exist:"
exists "core/crates/urace/src/runtime_loop/loop_context.rs"
exists "core/crates/urace/src/runtime_loop/p2p_dispatch.rs"
exists "core/crates/urace/src/cli_runtime.rs"
exists "core/crates/urace/src/cli_setup.rs"
exists "core/crates/urace/src/cli_settlement.rs"
exists "core/crates/urace/src/cli_network.rs"
exists "core/crates/urace/src/cli_integration.rs"
echo ""
if [ "$FAIL" -eq 0 ]; then
    echo "PASS — all file size targets met"
else
    echo "FAIL — one or more targets exceeded"
    exit 1
fi
