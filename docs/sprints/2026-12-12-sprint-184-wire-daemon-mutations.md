# Sprint 184 — Wire daemon-dependent mutations

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

`product create/activate/switch`, `blocker resolve`, `milestone add`, and `inbox` commands currently print "not yet wired" or "requires daemon". Wire each through the existing `RuntimeHandle` in-process bridge (Sprint 49). Each command sends a typed request to the daemon's command channel; the daemon responds with a structured result. No new daemon capabilities are added — only existing `GoalStore` and `WorkMarket` operations are exposed through typed request variants. This makes the CLI a complete operator surface rather than a mix of live and stub commands.

## Background

- `urace/src/cli_work.rs` — product, blocker, milestone, inbox arms; most return stub strings
- `urace-mcp/src/server.rs` — `RuntimeHandle` with request/response channel; existing request types listed
- `urace-goals/src/` — `GoalStore` already supports create, activate, list; operations exist but not reachable from CLI via daemon
- `urace/tests/` — CLI daemon mutation test file absent

## Changes required

### `urace-mcp/src/server.rs` (RuntimeHandle request types)

Add request variants:
- `ProductCreate { name: String, description: String }`
- `ProductActivate { product_id: String }`
- `ProductSwitch { product_id: String }`
- `BlockerResolve { blocker_id: String }`
- `MilestoneAdd { goal_id: String, title: String, due_date: Option<String> }`
- `InboxList`

Each variant has a corresponding response type. The daemon's command handler match arm calls the appropriate `GoalStore` or `WorkMarket` method and sends the response back.

### `urace/src/cli_work.rs`

Replace stub arms with `RuntimeHandle::send(request).await` calls:
- `product create` → `ProductCreate`
- `product activate` → `ProductActivate`
- `product switch` → `ProductSwitch`
- `blocker resolve` → `BlockerResolve`
- `milestone add` → `MilestoneAdd`
- `inbox` → `InboxList`

Each arm prints structured output on success; prints authority denial message if daemon returns a §62z denial.

### `urace/src/cli_integration.rs`

Ensure `RuntimeHandle` is passed down from `main` to all CLI handler modules that need it.

### `urace/tests/cli_daemon_mutations.rs`

New test file. Test `product_create_via_cli`: instantiate an in-process daemon with a `GoalStore`; call the `ProductCreate` request handler directly; assert the goal store contains the new product entry.

## Acceptance criteria

```sh
cargo test -p urace --test cli_daemon_mutations -- product_create_via_cli
```

## What this closes

G134 — product/blocker/milestone/inbox mutations silently fail because no daemon path exists; operators cannot perform these operations without direct GoalStore API access.

## Dependencies

None
