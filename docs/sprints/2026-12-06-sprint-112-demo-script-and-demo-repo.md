# Sprint 112 — Demo script: scripts/demo.sh + examples/demo-repo/

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

No single command currently demonstrates URACE's value proposition to a new user. After `urace run`, outputs are scattered across JSONL files with no human-readable summary of what happened. This sprint adds `scripts/demo.sh` and the `examples/demo-repo/` fixture (started in Sprint 111) so a new user can run one command and see: tasks completed, cache hits on second run, UCR earned, cost savings.

## Background

**What exists:**
- `urace status --full` prints feature index and cycle health but not a narrative summary.
- `state/savings_*.jsonl` has per-call savings records but no aggregated summary in CLI output.
- `P2PRoutingCounters` on `LoopContext` tracks cache hits but is not surfaced in `urace status`.
- `examples/demo-repo/` is created in Sprint 111.

**What a new user needs to see in 60 seconds:**
1. URACE ran, completed ≥ 1 task.
2. On the second run against the same source, the task was served from cache (cost = 0).
3. UCR was minted.
4. Savings % is reported.

## Changes required

### `scripts/demo.sh` (new)

```bash
#!/usr/bin/env bash
# URACE demo — runs two cycles against examples/demo-repo, shows cache-hit savings.
# No real API key needed: uses stub planner + mock executor by default.
set -euo pipefail

DEMO_REPO="examples/demo-repo"
STATE_DIR="/tmp/urace-demo-$$"
BINARY="./target/debug/urace"

if [[ ! -f "${BINARY}" ]]; then
  echo "Building URACE..."
  cargo build -p urace --quiet
fi

mkdir -p "${STATE_DIR}"
trap "rm -rf ${STATE_DIR}" EXIT

echo "=== URACE Demo ==="
echo "Target: ${DEMO_REPO}"
echo ""

# --- Run 1: first cycle, no cache ---
echo "Run 1: improving ${DEMO_REPO}..."
"${BINARY}" run \
  --cycles 2 \
  --root "${STATE_DIR}" \
  --source "${DEMO_REPO}" \
  --safe 2>&1 | grep -E "(cycle|completed|mint|cache|UCR|savings)" | head -20

echo ""
echo "Run 1 complete."

# --- Run 2: second cycle, cache should fire ---
echo "Run 2: re-running (cache should serve previous result)..."
"${BINARY}" run \
  --cycles 2 \
  --root "${STATE_DIR}" \
  --source "${DEMO_REPO}" \
  --safe 2>&1 | grep -E "(cycle|completed|cache.hit|CacheHit|savings)" | head -20

echo ""
echo "=== Results ==="

# Parse state files for summary.
MINT_COUNT=$(grep -c '"mint"' "${STATE_DIR}/state/credit_journal.jsonl" 2>/dev/null || echo 0)
FEATURE_COUNT=$(wc -l < "${STATE_DIR}/state/feature_index.jsonl" 2>/dev/null || echo 0)
SAVINGS=$(grep '"cache_hit":true' "${STATE_DIR}/state"/savings_*.jsonl 2>/dev/null | wc -l || echo 0)

echo "  Improvements completed:  ${MINT_COUNT}"
echo "  Features in cache:       ${FEATURE_COUNT}"
echo "  Cache hits (free tasks): ${SAVINGS}"
echo ""

if [[ "${MINT_COUNT}" -ge 1 ]]; then
  echo "  [ok] URACE improved ${DEMO_REPO} and earned UCR."
fi
if [[ "${SAVINGS}" -ge 1 ]]; then
  echo "  [ok] Second run served ${SAVINGS} task(s) from cache at zero cost."
fi
echo ""
echo "Full status:"
"${BINARY}" status --full --root "${STATE_DIR}"
```

### `core/crates/urace/src/main.rs` — `urace status` cache hit counter

Currently `urace status --full` shows feature index entries but not `P2PRoutingCounters`. Add:

```
Features indexed:  N
Cache hits (session):  N
Savings recorded:  N calls
```

Read from:
- `ctx.feature_index.list()` — already done.
- `savings_*.jsonl` — count lines with `"cache_hit":true`.
- Surface these in the `handle_status()` function.

### `examples/demo-repo/` (coordinate with Sprint 111)

Ensure `examples/demo-repo/.urace/goals.toml` has a goal that works with the stub planner:
- The stub planner generates a minimal plan regardless of goal content.
- The stub executor (NativeBootstrapExecutor) returns a fixed quality score.
- This ensures `demo.sh` works without any API keys.

## Acceptance criteria

```sh
# No API key needed:
cargo build -p urace
bash scripts/demo.sh
```

Output shows:
```
=== Results ===
  Improvements completed:  2
  Features in cache:       1
  Cache hits (free tasks): 1

  [ok] URACE improved examples/demo-repo and earned UCR.
  [ok] Second run served 1 task(s) from cache at zero cost.
```

```sh
cargo test --workspace
```

Green. No new test needed — demo.sh is the acceptance proof.

## What this closes

This is the "one-command demo" that proves URACE's value proposition without external infrastructure. Any potential OSS user or contributor can clone the repo, run `bash scripts/demo.sh`, and see the recursive improvement + cache savings story in 60 seconds.

## Dependencies

Sprint 111 (examples/demo-repo/ fixture), Sprint 107 (remote_asset_cache wire optional — demo uses local registry)
