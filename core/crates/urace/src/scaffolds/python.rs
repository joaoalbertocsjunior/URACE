//! A12 — Python starter scaffold.

use super::{write_if_absent, Scaffold};
use std::path::{Path, PathBuf};

pub struct PythonScaffold;

impl Scaffold for PythonScaffold {
    fn lang_name(&self) -> &'static str {
        "python"
    }

    fn apply(&self, project_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
        let mut created = Vec::new();

        let req = project_dir.join("requirements.txt");
        if let Some(p) = write_if_absent(&req, REQUIREMENTS)? {
            created.push(p);
        }

        let agent = project_dir.join("agents").join("starter.py");
        if let Some(p) = write_if_absent(&agent, STARTER_PY)? {
            created.push(p);
        }

        Ok(created)
    }
}

const REQUIREMENTS: &str = "\
anthropic>=0.26
httpx>=0.27
";

const STARTER_PY: &str = r#"# URACE Python starter agent
# Reads URACE runtime state and submits a task via the local API.
#
# Usage:
#   pip install -r requirements.txt
#   URACE_TOKEN=<your-token> python agents/starter.py

import os
import httpx

URACE_BASE = os.getenv("URACE_BASE", "http://127.0.0.1:7400")
URACE_TOKEN = os.getenv("URACE_TOKEN", "")


def get_status() -> dict:
    r = httpx.get(f"{URACE_BASE}/api/status", headers={"Authorization": f"Bearer {URACE_TOKEN}"})
    r.raise_for_status()
    return r.json()


def synthesise(spec: str) -> str:
    r = httpx.post(
        f"{URACE_BASE}/api/solo",
        json={"spec": spec},
        headers={"Authorization": f"Bearer {URACE_TOKEN}"},
    )
    r.raise_for_status()
    return r.json().get("claim_id", "")


if __name__ == "__main__":
    status = get_status()
    print(f"cycle_count={status.get('cycle_count', 0)}")
    claim_id = synthesise("Add a health-check endpoint that returns 200 OK.")
    print(f"claim_id={claim_id}")
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn creates_expected_files() {
        let dir = TempDir::new().unwrap();
        let scaffold = PythonScaffold;
        let created = scaffold.apply(dir.path()).unwrap();
        assert_eq!(created.len(), 2);
        assert!(dir.path().join("requirements.txt").exists());
        assert!(dir.path().join("agents/starter.py").exists());
    }

    #[test]
    fn idempotent_on_second_call() {
        let dir = TempDir::new().unwrap();
        let scaffold = PythonScaffold;
        scaffold.apply(dir.path()).unwrap();
        let second = scaffold.apply(dir.path()).unwrap();
        assert!(second.is_empty(), "second apply must skip existing files");
    }
}
