# Sprint 102 — 10-minute onboarding: verified end-to-end new-install script

**Date:** 2026-12-06
**Status:** Planned

## Goal

A new operator can install URACE, run `urace init`, set their API key, and see a goal complete with UCR minted — all within 10 minutes. A shell script test verifies this sequence against a real binary build.

## Background

After Sprints 95 (init wizard), 56 (OpenHands setup), 65 (UCR balance), and 71 (Tier 1 E2E), all individual pieces work. The 10-minute onboarding test assembles them into a scripted verification.

`cargo build --release` produces the `urace` binary. The test script uses only CLI commands — no Rust source.

## Gap

1. No onboarding script exists.
2. `urace init` (Sprint 95) needs to work non-interactively with just an API key.
3. The `--cycles N` flag on `urace run` needs to allow exactly N cycles and then exit — currently the loop runs indefinitely.
4. No assertion on exit code for `urace run --cycles N`.

## Changes required

### `core/crates/urace/src/cli.rs`

Add `--cycles N` to `RunArgs`:
```rust
#[arg(long)]
pub cycles: Option<u64>,
```
(Verify this already exists — if so, verify it causes the daemon to exit after N cycles.)

### `core/crates/urace/src/runtime_loop/mod.rs` — `run_loop`

If `config.runtime_workflow.max_cycles` is set (new field), exit after that many cycles with exit code 0.

Alternatively: wire `--cycles N` from args through config as `runtime_workflow.max_cycles`.

### `scripts/onboarding_test.sh` (new)

```bash
#!/bin/bash
set -e
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-sk-test-invalid}"
TMPDIR=$(mktemp -d)
export URACE_ROOT="$TMPDIR"

# 1. Init
cargo run --release -- init --non-interactive --safe 2>&1 | grep -q "Config written"
echo "PASS: init"

# 2. Run 2 cycles
cargo run --release -- run --cycles 2 2>&1 | grep -q "cycle"
echo "PASS: run"

# 3. Status
cargo run --release -- status --json | python3 -c "import sys,json; d=json.load(sys.stdin); assert d.get('cycle_count',0) >= 2"
echo "PASS: status"

# 4. Balance
cargo run --release -- balance 2>&1 | grep -q "UCR"
echo "PASS: balance"

echo "=== Onboarding test: ALL PASS ==="
rm -rf "$TMPDIR"
```

### CI workflow

```yaml
- name: Onboarding test
  run: bash scripts/onboarding_test.sh
  env:
    ANTHROPIC_API_KEY: ${{ secrets.ANTHROPIC_API_KEY_TEST }}
```

## Acceptance criteria

```sh
bash scripts/onboarding_test.sh
# → "=== Onboarding test: ALL PASS ==="

Time from `cargo run -- init` to `cargo run -- status` showing cycle_count >= 2: < 60s.

cargo test  # workspace green
```

## Dependencies

Sprints 95 (init wizard), 65 (balance CLI), 71 (Tier 1 E2E)
