# Real executor runbook

Proves URACE's improvement loop with a real OpenHands executor and Anthropic API.

## Prerequisites

| Requirement | How to satisfy |
|---|---|
| `ANTHROPIC_API_KEY` | Export your Anthropic API key |
| OpenHands running | `docker run -p 3000:3000 ghcr.io/all-hands-ai/openhands:latest` |
| URACE binary | `cd core && cargo build --release` |

## Running

```sh
export ANTHROPIC_API_KEY=sk-ant-...
export URACE_OPENHANDS_URL=http://localhost:3000   # default

bash scripts/real_executor_test.sh examples/demo-repo
```

You can also point it at any local Rust/Python/JS repo:

```sh
bash scripts/real_executor_test.sh /path/to/your/repo
```

## What to look for

```
[ok] UCR minted — improvement loop completed successfully
[ok] Feature indexed — asset registry populated for future cache hits
```

If `UCR mints: 0`, the executor ran but the output scored below `quality_threshold`.
Lower the threshold in `.urace/goals.toml` or inspect the output in the state directory.

## State directory

The script writes to `.real_executor_test_state/` in the current directory.
Inspect logs there or run `urace --root .real_executor_test_state status --full`.

## CI

This test is not in CI — it requires live infrastructure.
The mock-based CI gate is `cargo test -p urace -- tier1_e2e_smoke`.
