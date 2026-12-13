# Sprint 185 — Wire work market RPC + GitHub webhook

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

`urace work list` and `urace work bid` connect to the live `WorkMarket` via `RuntimeHandle` — no longer stubs. `urace github push-goals` sends goals to GitHub Issues via the `octocrab` crate (env-gated: `GITHUB_TOKEN`). Both operations are §62z-gated. This removes two of the largest remaining stub surfaces in the CLI and gives operators a path to publish URACE goals to their GitHub project without manual copy-paste.

## Background

- `urace/src/cli_work.rs` — `work list` and `work bid` arms; currently stubs
- `urace-work/src/work_market.rs` — `WorkMarket` with `list_bids()` and `submit_bid()` methods; not reachable from CLI via daemon
- `urace-mcp/src/server.rs` — `RuntimeHandle` from Sprint 49; bid-related request types absent
- `Cargo.toml` — `octocrab` not yet a dependency

## Changes required

### `urace-work/src/work_market.rs`

Expose `list_open_tasks(capability: Option<&str>) -> Vec<TaskSummary>` and `submit_bid(task_id: &str, price_ucr: u64, peer_id: &str) -> Result<BidId>` as public methods callable from the daemon handler.

### `urace-mcp/src/server.rs` (RuntimeHandle)

Add request variants `WorkList { capability: Option<String> }` and `WorkBid { task_id: String, price_ucr: u64 }`. Daemon handler calls the corresponding `WorkMarket` methods. §62z scope for `WorkBid` is `"financial"` (bid submission involves UCR commitment).

### `urace/src/cli_work.rs`

Wire `work list` to `WorkList` request; print table of task summaries. Wire `work bid` to `WorkBid` request; print bid confirmation or authority denial. Add `github push-goals` arm: read goals from `GoalStore` via `RuntimeHandle`; for each active goal, create a GitHub Issue via `octocrab::issues::CreateIssue`; print issue URLs. Skip silently if `GITHUB_TOKEN` not set (with a warning).

### `Cargo.toml`

Add `octocrab = { version = "0.41", optional = true }` to `urace` crate under a `github` feature (default on).

### `urace/tests/work_market_cli.rs`

New test file. Test `work_list_returns_live_queue`: insert a task into `WorkMarket` in a test-mode daemon; call `WorkList` handler; assert the returned list contains the task. Test `github_push_goals_env_gated` marked `#[ignore]` without `GITHUB_TOKEN` env: reads `GITHUB_TOKEN` and `GITHUB_REPO` env vars; pushes a single test goal; asserts issue URL returned is non-empty.

## Acceptance criteria

```sh
cargo test -p urace --test work_market_cli -- work_list_returns_live_queue
```

## What this closes

G135 — `urace work list` and `urace work bid` are stubs that do not interact with the live `WorkMarket`; `urace github push-goals` does not exist, requiring operators to manually copy goals to GitHub Issues.

## Dependencies

Sprint 184
