//! MCP tool definitions.
//!
//! Each `McpTool` is a static description of a URACE capability exposed
//! to MCP clients.  Actual execution happens in `server.rs` after the
//! §62z authority gate is checked.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A single MCP tool descriptor (matches the MCP `tools/list` schema).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
    pub annotations: ToolAnnotations,
}

/// Annotations describing the safety properties of a tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolAnnotations {
    #[serde(rename = "readOnlyHint")]
    pub read_only: bool,
    #[serde(rename = "destructiveHint")]
    pub destructive: bool,
}

impl McpTool {
    fn read_only(name: &str, description: &str, schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema: schema,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
            },
        }
    }

    fn mutating(name: &str, description: &str, schema: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema: schema,
            annotations: ToolAnnotations {
                read_only: false,
                destructive: false,
            },
        }
    }
}

/// The registry of all tools exposed by this MCP server.
#[derive(Debug, Clone)]
pub struct ToolRegistry {
    tools: Vec<McpTool>,
}

impl ToolRegistry {
    /// Build the default URACE tool registry.
    pub fn new() -> Self {
        Self {
            tools: vec![
                // ── URACE-internal tools ─────────────────────────────────────
                McpTool::read_only(
                    "list_sources",
                    "List all registered URACE sources and their current sync status.",
                    json!({
                        "type": "object",
                        "properties": {},
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "sync_source",
                    "Trigger a sync for a named source. Requires authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "name": {
                                "type": "string",
                                "description": "The registered name of the source to sync."
                            }
                        },
                        "required": ["name"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "get_work_queue",
                    "Return the current work queue with pending and active tasks.",
                    json!({
                        "type": "object",
                        "properties": {},
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "get_settlement_status",
                    "Return recent settlement results from the ledger.",
                    json!({
                        "type": "object",
                        "properties": {},
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "get_status",
                    "Return the runtime loop status (running, cycle count, last outcome).",
                    json!({
                        "type": "object",
                        "properties": {},
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "get_goals",
                    "Return the list of tracked goals and their current status.",
                    json!({
                        "type": "object",
                        "properties": {},
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "post_work_task",
                    "Post a work task to the market. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "task_id": {"type": "string", "description": "Unique task identifier"},
                            "capabilities": {
                                "type": "array",
                                "items": {"type": "string"},
                                "description": "Required executor capabilities"
                            },
                            "budget_ucr": {"type": "integer", "description": "Budget in UCR base units"}
                        },
                        "required": ["task_id"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "get_audit_events",
                    "Return recent audit events from the signed audit ledger.",
                    json!({
                        "type": "object",
                        "properties": {
                            "limit": {"type": "integer", "description": "Maximum number of events to return (default 50)"}
                        },
                        "required": [],
                        "additionalProperties": false,
                    }),
                ),
                // ── GitHub tools (read-only) ──────────────────────────────────
                McpTool::read_only(
                    "github_read_agents_md",
                    "Read AGENTS.md from a registered GitHub source.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."}
                        },
                        "required": ["source_id"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "github_read_skill_md",
                    "Read SKILL.md from a registered GitHub source.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."}
                        },
                        "required": ["source_id"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "github_list_issues",
                    "List open issues from a registered GitHub source.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."}
                        },
                        "required": ["source_id"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::read_only(
                    "github_list_prs",
                    "List open pull requests from a registered GitHub source.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."}
                        },
                        "required": ["source_id"],
                        "additionalProperties": false,
                    }),
                ),
                // ── GitHub tools (mutating — §62z required) ───────────────────
                McpTool::mutating(
                    "github_create_issue",
                    "Create a new GitHub issue. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "title": {"type": "string", "description": "Issue title."},
                            "body": {"type": "string", "description": "Issue body (Markdown)."},
                            "labels": {
                                "type": "array",
                                "items": {"type": "string"},
                                "description": "Optional labels to apply."
                            }
                        },
                        "required": ["source_id", "title", "body"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_close_issue",
                    "Close a GitHub issue by number. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "issue_number": {"type": "integer", "description": "Issue number to close."},
                            "reason": {"type": "string", "description": "Optional reason for closing."}
                        },
                        "required": ["source_id", "issue_number"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_create_pr",
                    "Create a pull request. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "title": {"type": "string", "description": "PR title."},
                            "body": {"type": "string", "description": "PR description (Markdown)."},
                            "head": {"type": "string", "description": "Head branch name."},
                            "base": {"type": "string", "description": "Base branch name."}
                        },
                        "required": ["source_id", "title", "body", "head", "base"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_trigger_workflow",
                    "Trigger a GitHub Actions workflow. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "workflow_id": {"type": "string", "description": "Workflow filename or ID."},
                            "ref": {"type": "string", "description": "Git ref to run the workflow on."},
                            "inputs": {"type": "object", "description": "Optional workflow input parameters."}
                        },
                        "required": ["source_id", "workflow_id", "ref"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_update_file",
                    "Create or update a file in a GitHub repository. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "path": {"type": "string", "description": "File path in the repository."},
                            "content": {"type": "string", "description": "New file content (plain text or base64)."},
                            "message": {"type": "string", "description": "Commit message."},
                            "branch": {"type": "string", "description": "Optional branch name (defaults to repo default)."}
                        },
                        "required": ["source_id", "path", "content", "message"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_create_release",
                    "Create a GitHub release for a registered source repository. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "tag": {"type": "string", "description": "Git tag for the release."},
                            "name": {"type": "string", "description": "Release name/title."},
                            "body": {"type": "string", "description": "Release notes (Markdown)."},
                            "draft": {"type": "boolean", "description": "Whether to create as a draft (default false)."}
                        },
                        "required": ["source_id", "tag", "name", "body"],
                        "additionalProperties": false,
                    }),
                ),
                McpTool::mutating(
                    "github_comment_on_issue",
                    "Post a comment on a GitHub issue or pull request. Requires §62z authority confirmation.",
                    json!({
                        "type": "object",
                        "properties": {
                            "source_id": {"type": "string", "description": "The registered source ID for the GitHub repo."},
                            "issue_number": {"type": "integer", "description": "Issue or PR number to comment on."},
                            "body": {"type": "string", "description": "Comment body (Markdown)."}
                        },
                        "required": ["source_id", "issue_number", "body"],
                        "additionalProperties": false,
                    }),
                ),
                // ── Executor tool ─────────────────────────────────────────────
                McpTool::mutating(
                    "execute_task",
                    "Submit a task payload for sandboxed execution via the runtime executor pool. \
                     Requires §62z authority confirmation (scope: implementation).",
                    json!({
                        "type": "object",
                        "properties": {
                            "goal_id": {
                                "type": "string",
                                "description": "Goal ID this execution is associated with."
                            },
                            "payload": {
                                "type": "string",
                                "description": "Code or instruction string to execute in the sandbox."
                            }
                        },
                        "required": ["goal_id", "payload"],
                        "additionalProperties": false,
                    }),
                ),
            ],
        }
    }

    /// Return all tools (for `tools/list`).
    pub fn all(&self) -> &[McpTool] {
        &self.tools
    }

    /// Look up a tool by name.
    pub fn get(&self, name: &str) -> Option<&McpTool> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Whether a tool is read-only (no authority gate needed for reads).
    pub fn is_read_only(&self, name: &str) -> bool {
        self.get(name)
            .map(|t| t.annotations.read_only)
            .unwrap_or(false)
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns true for every tool that constitutes a qualifying action under §62z:
/// goal creation, spending budget, mutating external state, or modifying runtime config.
/// Returns `true` for tools that require §62z authority confirmation before execution.
///
/// Read-only tools (`list_sources`, `get_status`, etc.) return `false` and bypass
/// the authority gate. Mutating tools return `true` and are blocked until the gate
/// returns [`urace_types::AuthorityOutcome::AutonomouslyAuthorized`].
pub fn is_qualifying_mcp_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "sync_source"
            | "post_work_task"
            | "execute_task"
            | "github_create_issue"
            | "github_close_issue"
            | "github_create_pr"
            | "github_trigger_workflow"
            | "github_update_file"
            | "github_create_release"
            | "github_comment_on_issue"
    )
}

/// Returns the §62z authority scope required for a named tool, or `None` for read-only tools.
///
/// | Scope | Required delegation | Tools |
/// |-------|-------------------|-------|
/// | `"financial"` | `financial_operations` | `post_work_task` |
/// | `"runtime"` | standard autonomy | `sync_source`, `github_trigger_workflow` |
/// | `"implementation"` | standard autonomy | `execute_task`, GitHub write ops |
/// | `"documentation"` | standard autonomy | `github_create_release` |
/// | `None` | — | All read-only tools |
///
/// Used by [`crate::server`] to enforce the §62z authority gate on every mutating call.
pub fn authority_scope_for_tool(tool_name: &str) -> Option<&'static str> {
    match tool_name {
        "post_work_task" => Some("financial"),
        "sync_source" | "github_trigger_workflow" => Some("runtime"),
        "execute_task"
        | "github_create_issue"
        | "github_close_issue"
        | "github_create_pr"
        | "github_update_file"
        | "github_comment_on_issue" => Some("implementation"),
        "github_create_release" => Some("documentation"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_twenty_tools() {
        let reg = ToolRegistry::new();
        assert_eq!(reg.all().len(), 20);
    }

    #[test]
    fn list_sources_is_read_only() {
        let reg = ToolRegistry::new();
        assert!(reg.is_read_only("list_sources"));
    }

    #[test]
    fn sync_source_is_mutating() {
        let reg = ToolRegistry::new();
        assert!(!reg.is_read_only("sync_source"));
    }

    #[test]
    fn unknown_tool_returns_none() {
        let reg = ToolRegistry::new();
        assert!(reg.get("does_not_exist").is_none());
    }

    #[test]
    fn qualifying_tools_identified_correctly() {
        // All the mutating tools must return true
        for name in &[
            "sync_source",
            "post_work_task",
            "execute_task",
            "github_create_issue",
            "github_close_issue",
            "github_create_pr",
            "github_trigger_workflow",
            "github_update_file",
            "github_create_release",
            "github_comment_on_issue",
        ] {
            assert!(is_qualifying_mcp_tool(name), "{name} should be qualifying");
        }
    }

    #[test]
    fn read_only_tools_are_not_qualifying() {
        // These must return false — names match what is in the registry
        for name in &["list_sources", "get_work_queue", "get_status"] {
            if authority_scope_for_tool(name).is_none() {
                assert!(
                    !is_qualifying_mcp_tool(name),
                    "{name} should not be qualifying"
                );
            }
        }
    }

    #[test]
    fn authority_scope_financial_for_post_work_task() {
        assert_eq!(
            authority_scope_for_tool("post_work_task"),
            Some("financial")
        );
    }

    #[test]
    fn authority_scope_runtime_for_sync_source() {
        assert_eq!(authority_scope_for_tool("sync_source"), Some("runtime"));
    }

    #[test]
    fn authority_scope_implementation_for_execute_task() {
        assert_eq!(
            authority_scope_for_tool("execute_task"),
            Some("implementation")
        );
    }

    #[test]
    fn execute_task_is_qualifying() {
        assert!(is_qualifying_mcp_tool("execute_task"));
    }
}
