# Sprint 154 — Contributor setup script and CONTRIBUTING.md

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`scripts/dev-setup.sh` checks the Rust toolchain, runs `cargo check --workspace`, and runs the Tier 1 smoke test. Prints "URACE dev environment ready" on success. `CONTRIBUTING.md` covers architecture (layer map), test cheatsheet, invariant summary, and PR checklist. A first-time contributor can be productive within 15 minutes.

## Background

Sprint 116 added `docs/QUICKSTART.md` for operators. Contributor onboarding is distinct: contributors need to understand the layer map, the §62z invariant, the append-only ledger rule, and how to run the test tiers before submitting a PR. No such document or setup script exists.

`scripts/` already contains `demo.sh`, `real_executor_test.sh`, and `onboarding_test.sh` from prior sprints — the new script follows their pattern.

## Changes required

### `scripts/dev-setup.sh` (new)

```bash
#!/usr/bin/env bash
set -euo pipefail

# 1. Check Rust toolchain
if ! command -v rustup &>/dev/null; then
    echo "rustup not found — installing..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    source "$HOME/.cargo/env"
fi
rustup show

# 2. Build check
cd "$(dirname "$0")/../core"
cargo check --workspace

# 3. Tier 1 smoke test
cargo test -p urace -- tier1_e2e_smoke

echo "URACE dev environment ready"
```

### `CONTRIBUTING.md` (new, repo root)

Sections:
- Architecture: layer map table (mirrors CLAUDE.md layout)
- Build and test: `cargo build`, `cargo test --workspace`, tier commands
- Hard invariants: §62z authority boundary, append-only ledger, no silent swallowing
- PR checklist: implement = document same PR, constants from single source, seccomp guard, CartelGuard hooks
- Running the full release gate: `.github/workflows/release-gate.yml` tiers

## Acceptance criteria

```sh
bash scripts/dev-setup.sh
test -f CONTRIBUTING.md
grep -q "§62z" CONTRIBUTING.md
grep -q "PR checklist" CONTRIBUTING.md
```

`dev-setup.sh` exits 0 on a system with Rust installed. `CONTRIBUTING.md` exists with §62z reference and PR checklist heading.

## What this closes

Sprint 116 added `docs/QUICKSTART.md` for operators. No equivalent exists for contributors. A contributor who clones the repo has no documented path to understand the layer map, the §62z invariant, the append-only ledger rule, and the test tiers before submitting a PR. `scripts/dev-setup.sh` and `CONTRIBUTING.md` close that gap — a first-time contributor can be productive within 15 minutes.

## Dependencies

Sprint 120 (MVP baseline, Tier 1 tests stable)
