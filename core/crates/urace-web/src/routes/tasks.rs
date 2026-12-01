//! Task injection endpoint for standalone (non-P2P) operation.
//!
//! Allows the user's product to submit tasks directly to the URACE daemon
//! without requiring a live P2P peer network.  Tasks are written to
//! `state/task_inbox.jsonl`; the daemon picks them up on each cycle, runs the
//! §62z authority check, executes via the sandboxed executor pool, and writes
//! results to `state/task_results.jsonl`.
//!
//! ## Endpoints
//! - `POST /api/tasks/submit`     — submit a new task; returns `task_id`
//! - `GET  /api/tasks/{task_id}`  — poll result for a submitted task

use crate::{auth::BearerToken, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write as _;
use std::path::PathBuf;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/submit", post(submit_task))
        .route("/:task_id", get(get_task_result))
}

// ── Types ──────────────────────────────────────────────────────────────────────

/// Incoming task submission from the user's product.
#[derive(Debug, Deserialize)]
pub struct TaskSubmitRequest {
    /// Human-readable description of the task (also used as the prompt/goal).
    pub description: String,
    /// Code or prompt to execute inside the sandbox.
    pub code: String,
    /// Authority scope for the §62z gate (e.g. `"executor"`, `"product_improvement"`).
    #[serde(default = "default_scope")]
    pub scope: String,
    /// Executor capabilities required (e.g. `["python"]`).
    #[serde(default = "default_capabilities")]
    pub required_capabilities: Vec<String>,
    /// UCR budget for this task (0 = no monetary limit enforced).
    #[serde(default)]
    pub budget_ucr: i64,
    /// Wall-clock timeout in seconds (default 30, capped at 300).
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_scope() -> String {
    "executor".to_string()
}

fn default_capabilities() -> Vec<String> {
    vec!["python".to_string()]
}

fn default_timeout() -> u64 {
    30
}

/// Journal entry written to `state/task_inbox.jsonl`.
#[derive(Debug, Serialize, Deserialize)]
pub struct TaskInboxEntry {
    pub task_id: String,
    pub submitted_at: u64,
    pub scope: String,
    pub description: String,
    pub code: String,
    pub required_capabilities: Vec<String>,
    pub budget_ucr: i64,
    pub timeout_secs: u64,
}

/// Result entry written to `state/task_results.jsonl` by the daemon.
#[derive(Debug, Serialize, Deserialize)]
pub struct TaskResultEntry {
    pub task_id: String,
    pub processed_at: u64,
    /// `"completed"`, `"denied"`, `"failed"`, or `"error"`.
    pub status: String,
    pub output: Option<String>,
    pub error: Option<String>,
    /// §62z resolution outcome string.
    pub authority_outcome: String,
    pub cost_usd: f64,
}

// ── Helpers ────────────────────────────────────────────────────────────────────

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Derive a task_id from (description, submitted_at) — no uuid dependency.
fn derive_task_id(description: &str, submitted_at: u64) -> String {
    let mut h = Sha256::new();
    h.update(b"urace-task-id-v1\x00");
    h.update(submitted_at.to_le_bytes());
    h.update(description.as_bytes());
    let bytes = h.finalize();
    // 16 hex chars = 8 bytes of entropy — sufficient for session-scoped ids.
    bytes[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn inbox_path(root: &std::path::Path) -> PathBuf {
    root.join("state").join("task_inbox.jsonl")
}

fn results_path(root: &std::path::Path) -> PathBuf {
    root.join("state").join("task_results.jsonl")
}

/// Append a JSON value as a single line to a JSONL file.
fn append_jsonl(path: &std::path::Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// Read all JSONL entries from `path`; silently skips corrupt lines.
fn read_jsonl(path: &std::path::Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

// ── Handlers ───────────────────────────────────────────────────────────────────

/// `POST /api/tasks/submit`
///
/// Validates the payload, generates a task_id, writes to `state/task_inbox.jsonl`,
/// and returns `{"task_id": "...", "status": "queued", "poll": "/api/tasks/{task_id}"}`.
///
/// The daemon picks up the task on its next cycle, runs §62z, executes in the
/// sandbox, and writes the result to `state/task_results.jsonl`.
async fn submit_task(
    State(s): State<AppState>,
    _auth: BearerToken,
    Json(req): Json<TaskSubmitRequest>,
) -> impl IntoResponse {
    // Input validation at system boundary.
    if req.description.trim().is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "description must not be empty"})),
        );
    }
    if req.code.trim().is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "code must not be empty"})),
        );
    }
    if req.required_capabilities.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "required_capabilities must not be empty"})),
        );
    }
    if req.budget_ucr < 0 {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": "budget_ucr must be >= 0"})),
        );
    }

    let submitted_at = unix_now();
    let task_id = derive_task_id(&req.description, submitted_at);
    let timeout_secs = req.timeout_secs.min(300); // hard cap at 5 minutes

    let entry = TaskInboxEntry {
        task_id: task_id.clone(),
        submitted_at,
        scope: req.scope,
        description: req.description,
        code: req.code,
        required_capabilities: req.required_capabilities,
        budget_ucr: req.budget_ucr,
        timeout_secs,
    };

    let value = match serde_json::to_value(&entry) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("serialization error: {e}")})),
            );
        }
    };

    if let Err(e) = append_jsonl(&inbox_path(&s.root), &value) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": format!("failed to write to task inbox: {e}")})),
        );
    }

    (
        StatusCode::ACCEPTED,
        Json(json!({
            "task_id": task_id,
            "status": "queued",
            "submitted_at": submitted_at,
            "poll": format!("/api/tasks/{task_id}"),
        })),
    )
}

/// `GET /api/tasks/{task_id}`
///
/// Looks up the result for `task_id` in `state/task_results.jsonl`.
/// Returns 200 with the result when processed, 202 with `status: "queued"` when
/// the task exists in the inbox but hasn't been processed yet, or 404 otherwise.
async fn get_task_result(
    State(s): State<AppState>,
    _auth: BearerToken,
    Path(task_id): Path<String>,
) -> impl IntoResponse {
    // Check results first.
    let results = read_jsonl(&results_path(&s.root));
    for entry in &results {
        if entry.get("task_id").and_then(|v| v.as_str()) == Some(&task_id) {
            return (StatusCode::OK, Json(entry.clone()));
        }
    }

    // Not in results — check if it's in the inbox (queued).
    let inbox = read_jsonl(&inbox_path(&s.root));
    for entry in &inbox {
        if entry.get("task_id").and_then(|v| v.as_str()) == Some(&task_id) {
            return (
                StatusCode::ACCEPTED,
                Json(json!({
                    "task_id": task_id,
                    "status": "queued",
                    "submitted_at": entry.get("submitted_at"),
                })),
            );
        }
    }

    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": format!("task {task_id} not found")})),
    )
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_task_id_is_deterministic() {
        let id1 = derive_task_id("fix login bug", 1_700_000_000);
        let id2 = derive_task_id("fix login bug", 1_700_000_000);
        assert_eq!(id1, id2);
        assert_eq!(id1.len(), 16, "id should be 16 hex chars");
    }

    #[test]
    fn derive_task_id_differs_on_description() {
        let id1 = derive_task_id("task A", 1_700_000_000);
        let id2 = derive_task_id("task B", 1_700_000_000);
        assert_ne!(id1, id2);
    }

    #[test]
    fn derive_task_id_differs_on_time() {
        let id1 = derive_task_id("same description", 1_000);
        let id2 = derive_task_id("same description", 2_000);
        assert_ne!(id1, id2);
    }

    #[test]
    fn read_jsonl_empty_when_file_absent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.jsonl");
        assert!(read_jsonl(&path).is_empty());
    }

    #[test]
    fn append_and_read_jsonl_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        let v1 = json!({"task_id": "abc", "status": "queued"});
        let v2 = json!({"task_id": "def", "status": "done"});
        append_jsonl(&path, &v1).unwrap();
        append_jsonl(&path, &v2).unwrap();
        let entries = read_jsonl(&path);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["task_id"], "abc");
        assert_eq!(entries[1]["task_id"], "def");
    }

    #[test]
    fn read_jsonl_skips_corrupt_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        std::fs::write(&path, "{\"k\":1}\nnot-json\n{\"k\":2}\n").unwrap();
        let entries = read_jsonl(&path);
        assert_eq!(entries.len(), 2);
    }
}
