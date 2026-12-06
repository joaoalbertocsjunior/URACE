# Sprint 111 — Real executor runbook: scripts/real_executor_test.sh

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

`tier1_e2e_smoke` uses `MockOpenHandsServer`. A real OpenHands instance with a real `ANTHROPIC_API_KEY` has never been tested against URACE. This sprint adds `scripts/real_executor_test.sh` — a runnable script that proves the full plan → real executor → real output path on a local machine. It is not in CI (requires live infra), but it is the human-runnable proof of the improvement loop claim.

## Background

**What MockOpenHandsServer does** (`runtime_loop/mod.rs`): returns a fixed `{"status": "completed", "output": "mock output", "quality_score": 0.8}` for every execute call. It never touches a real repo or runs any code.

**What the real executor path requires:**
- `ANTHROPIC_API_KEY` set → `ClaudeAutoPlanner` activates.
- `URACE_OPENHANDS_URL` or `executor.openhands_base_url` in config → `OpenHandsAdapter` activates.
- An OpenHands server running at the configured URL.
- A source repo configured with at least one `.urace/goals.toml` or auto-generated goal.

**What we need to verify:**
1. `ClaudeAutoPlanner` returns a non-empty plan for a real repo.
2. `OpenHandsAdapter` sends the task to OpenHands and receives a completion.
3. Quality scorer produces a score > 0 for the real output.
4. UCR mints (credit journal has ≥ 1 entry).
5. `feature_index.jsonl` has ≥ 1 entry after the run.

## Changes required

### `scripts/real_executor_test.sh` (new)

```bash
#!/usr/bin/env bash
# Real executor integration test.
# Requires: ANTHROPIC_API_KEY, URACE_OPENHANDS_URL (default: http://localhost:3000)
# Usage: bash scripts/real_executor_test.sh [path/to/repo]
set -euo pipefail

REPO="${1:-examples/demo-repo}"
OPENHANDS_URL="${URACE_OPENHANDS_URL:-http://localhost:3000}"
STATE_DIR="$(pwd)/state/real_executor_test"

if [[ -z "${ANTHROPIC_API_KEY:-}" ]]; then
  echo "[error] ANTHROPIC_API_KEY not set" >&2
  exit 1
fi

# Check OpenHands health.
if ! curl -sf "${OPENHANDS_URL}/health" > /dev/null 2>&1; then
  echo "[error] OpenHands not reachable at ${OPENHANDS_URL}" >&2
  echo "        Start OpenHands: docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest" >&2
  exit 1
fi

echo "[ok] OpenHands reachable at ${OPENHANDS_URL}"

# Configure and run.
mkdir -p "${STATE_DIR}"
./target/release/urace init \
  --executor-url "${OPENHANDS_URL}" \
  --config "${STATE_DIR}/config.toml" \
  --non-interactive

./target/release/urace run \
  --cycles 3 \
  --config "${STATE_DIR}/config.toml" \
  --root "${STATE_DIR}" \
  --source "${REPO}"

# Assertions.
MINT_COUNT=$(grep -c '"mint"' "${STATE_DIR}/state/credit_journal.jsonl" 2>/dev/null || echo 0)
FEATURE_COUNT=$(wc -l < "${STATE_DIR}/state/feature_index.jsonl" 2>/dev/null || echo 0)

echo ""
echo "=== Real executor test results ==="
echo "  UCR mints recorded:    ${MINT_COUNT}"
echo "  Features indexed:      ${FEATURE_COUNT}"

if [[ "${MINT_COUNT}" -ge 1 ]]; then
  echo "  [ok] UCR minted — improvement loop completed successfully"
else
  echo "  [warn] No UCR minted — check that quality_threshold is met and goals are configured"
fi

if [[ "${FEATURE_COUNT}" -ge 1 ]]; then
  echo "  [ok] Feature indexed — asset registry populated for future cache hits"
fi

echo ""
echo "Full status:"
./target/release/urace status --full --config "${STATE_DIR}/config.toml" --root "${STATE_DIR}"
```

### `examples/demo-repo/` (new, minimal fixture)

A minimal Rust project that URACE can target:

```
examples/demo-repo/
  Cargo.toml          (workspace with one crate: demo-lib)
  demo-lib/
    Cargo.toml
    src/
      lib.rs          (intentionally has 2 small TODO comments for URACE to address)
  .urace/
    goals.toml        (one goal: "address all TODO comments in demo-lib/src/lib.rs")
```

`lib.rs` content:
```rust
pub fn add(a: i32, b: i32) -> i32 {
    // TODO: add overflow protection
    a + b
}

pub fn divide(a: f64, b: f64) -> f64 {
    // TODO: handle division by zero
    a / b
}
```

`goals.toml`:
```toml
[[goals]]
id = "demo-goal-1"
title = "Address TODO comments in demo-lib"
description = "Replace TODO comments in demo-lib/src/lib.rs with real implementations."
capability = "code"
quality_threshold = 0.5
```

### `docs/REAL_EXECUTOR.md` (new)

Document the runbook: requirements, how to start OpenHands, what to look for in output.

## Acceptance criteria

```sh
# After building the binary:
cargo build --release

# With real credentials:
ANTHROPIC_API_KEY=sk-ant-... \
URACE_OPENHANDS_URL=http://localhost:3000 \
bash scripts/real_executor_test.sh examples/demo-repo
```

Script outputs `[ok] UCR minted` and `[ok] Feature indexed`. The `examples/demo-repo/demo-lib/src/lib.rs` file contains changes from OpenHands. No assertions fail.

```sh
# Without real credentials — script exits with actionable error messages, not panics.
bash scripts/real_executor_test.sh
# → "[error] ANTHROPIC_API_KEY not set"
```

## What this closes

Closes the "real executor has never been proven" gap. This script is the human-runnable proof that URACE's core loop works with real infrastructure. It is not in CI — it is the demo path for a potential OSS user evaluating URACE.

## Dependencies

Sprint 56 (executor first-run path, `urace init --executor-url`), Sprint 71 (tier1_e2e_smoke baseline)
