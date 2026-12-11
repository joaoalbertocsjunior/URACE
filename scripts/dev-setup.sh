#!/usr/bin/env bash
set -euo pipefail

GREEN='\033[0;32m'
RED='\033[0;31m'
NC='\033[0m'

pass() { echo -e "${GREEN}✓${NC} $1"; }
fail() { echo -e "${RED}✗${NC} $1"; exit 1; }

# 1. Check Rust toolchain
if ! command -v rustup &>/dev/null; then
    echo "rustup not found — installing..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck source=/dev/null
    source "$HOME/.cargo/env"
fi
rustup show
pass "Rust toolchain present"

# 2. Build check
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT/core"

cargo check --workspace 2>&1 | tail -3
pass "cargo check --workspace"

# 3. Tier 1 smoke test
cargo test -p urace -- tier1_e2e_smoke --nocapture 2>&1 | tail -5
pass "Tier 1 smoke test"

echo ""
echo -e "${GREEN}URACE dev environment ready${NC}"
