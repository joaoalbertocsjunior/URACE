# URACE MCP Tools Reference

All tools are exposed via the MCP bridge when the `mcp` Cargo feature is enabled (default on).
Mutating tools require §62z authority confirmation before they execute — read-only tools do not.

Source of truth: `core/crates/urace-mcp/src/tools.rs` — `is_qualifying_mcp_tool()` and `authority_scope_for_tool()`.

## §62z scope model

| Scope | Required delegation | What it gates |
|-------|-------------------|---------------|
| `financial` | `financial_operations` | Work-task posting (UCR spend) |
| `runtime` | standard autonomy | Source sync, workflow triggers |
| `implementation` | standard autonomy | Code execution, GitHub write ops |
| `documentation` | standard autonomy | Release creation |
| _(none)_ | — | Read-only queries |

---

## Read-only tools

| Tool | Description |
|------|-------------|
| `list_sources` | List all registered URACE sources and their current sync status. |
| `get_work_queue` | Return the current work queue with pending and active tasks. |
| `get_settlement_status` | Return recent settlement results from the ledger. |
| `get_status` | Return the runtime loop status (running, cycle count, last outcome). |
| `get_goals` | Return the list of tracked goals and their current status. |
| `get_audit_events` | Return recent audit events from the signed audit ledger. `limit` (int, default 50). |
| `github_read_agents_md` | Read `AGENTS.md` from a registered GitHub source. Input: `source_id`. |
| `github_read_skill_md` | Read `SKILL.md` from a registered GitHub source. Input: `source_id`. |
| `github_list_issues` | List open issues from a registered GitHub source. Input: `source_id`. |
| `github_list_prs` | List open pull requests from a registered GitHub source. Input: `source_id`. |

---

## Mutating tools (§62z required)

| Tool | §62z scope | Required inputs | Description |
|------|-----------|-----------------|-------------|
| `sync_source` | `runtime` | `name` | Trigger a sync for a named source. |
| `post_work_task` | `financial` | `task_id` | Post a work task to the market. Requires `financial_operations` delegation. `capabilities` (array), `budget_ucr` (int) optional. |
| `execute_task` | `implementation` | `goal_id`, `payload` | Submit a task payload for sandboxed execution. |
| `github_create_issue` | `implementation` | `source_id`, `title`, `body` | Create a new GitHub issue. `labels` optional. |
| `github_close_issue` | `implementation` | `source_id`, `issue_number` | Close a GitHub issue. `reason` optional. |
| `github_create_pr` | `implementation` | `source_id`, `title`, `body`, `head`, `base` | Create a pull request. |
| `github_trigger_workflow` | `runtime` | `source_id`, `workflow_id`, `ref` | Trigger a GitHub Actions workflow. `inputs` optional. |
| `github_update_file` | `implementation` | `source_id`, `path`, `content`, `message` | Create or update a file in a repository. `branch` optional. |
| `github_create_release` | `documentation` | `source_id`, `tag`, `name`, `body` | Create a GitHub release. `draft` optional. |
| `github_comment_on_issue` | `implementation` | `source_id`, `issue_number`, `body` | Post a comment on an issue or PR. |

---

## Example: calling `post_work_task`

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "tools/call",
  "params": {
    "name": "post_work_task",
    "arguments": {
      "task_id": "task-improve-docs-001",
      "capabilities": ["code_generation"],
      "budget_ucr": 1000000
    }
  }
}
```

This call requires `financial_operations` delegation in the active authority config. Without it, `authority_scope_for_tool` returns `"financial"` and the §62z gate returns `DENIED`.

---

## Example: calling `execute_task`

```json
{
  "jsonrpc": "2.0",
  "id": 2,
  "method": "tools/call",
  "params": {
    "name": "execute_task",
    "arguments": {
      "goal_id": "goal-123",
      "payload": "Fix the failing tests in core/crates/urace/tests/"
    }
  }
}
```

Scope: `implementation`. Standard autonomy delegation is sufficient.
