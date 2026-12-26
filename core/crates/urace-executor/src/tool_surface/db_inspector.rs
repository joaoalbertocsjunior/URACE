//! A10 — DB inspector tool for executor use.
//!
//! Runs read-only SQL queries against a SQLite database inside the sandbox.
//! Other DB backends can be added by extending `DbBackend`.

use std::path::Path;
use std::process::{Command, Stdio};
use urace_authority::AuthorizationDecision;
use super::{require_allow, ToolKind};

#[derive(Debug)]
pub struct DbInspectorOutput {
    pub rows: String,
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum DbInspectorError {
    #[error("authority denied: {0}")]
    AuthDenied(String),
    #[error("db inspector invocation failed: {0}")]
    Invocation(String),
}

/// Database inspector supporting SQLite (default) via the `sqlite3` CLI.
pub struct DbInspectorTool;

impl DbInspectorTool {
    /// Run a read-only SQL query against `db_path` (relative to `sandbox_root`).
    pub fn query_sqlite(
        &self,
        sandbox_root: &Path,
        db_path: &Path,
        sql: &str,
        decision: &AuthorizationDecision,
    ) -> Result<DbInspectorOutput, DbInspectorError> {
        require_allow(decision, ToolKind::DbInspector)
            .map_err(DbInspectorError::AuthDenied)?;

        let full_db = sandbox_root.join(db_path);
        let out = Command::new("sqlite3")
            .args([full_db.to_str().unwrap_or(""), sql])
            .current_dir(sandbox_root)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| DbInspectorError::Invocation(e.to_string()))?;

        Ok(DbInspectorOutput {
            rows: String::from_utf8_lossy(&out.stdout).into_owned(),
            exit_code: out.status.code(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_authority::AuthorizationDecision;

    #[test]
    fn denied_returns_error() {
        let tool = DbInspectorTool;
        let res = tool.query_sqlite(
            Path::new("/tmp"),
            Path::new("test.db"),
            "SELECT 1;",
            &AuthorizationDecision::Deny("no".into()),
        );
        assert!(matches!(res.unwrap_err(), DbInspectorError::AuthDenied(_)));
    }
}
