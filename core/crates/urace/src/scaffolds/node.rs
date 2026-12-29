//! A12 — Node.js starter scaffold.

use super::{write_if_absent, Scaffold};
use std::path::{Path, PathBuf};

pub struct NodeScaffold;

impl Scaffold for NodeScaffold {
    fn lang_name(&self) -> &'static str {
        "node"
    }

    fn apply(&self, project_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
        let mut created = Vec::new();

        let pkg = project_dir.join("package.json");
        if let Some(p) = write_if_absent(&pkg, PACKAGE_JSON)? {
            created.push(p);
        }

        let agent = project_dir.join("agents").join("starter.js");
        if let Some(p) = write_if_absent(&agent, STARTER_JS)? {
            created.push(p);
        }

        Ok(created)
    }
}

const PACKAGE_JSON: &str = r#"{
  "name": "urace-agent",
  "version": "0.1.0",
  "type": "module",
  "dependencies": {
    "@anthropic-ai/sdk": "^0.26.0"
  },
  "scripts": {
    "start": "node agents/starter.js"
  }
}
"#;

const STARTER_JS: &str = r#"// URACE Node.js starter agent
// Reads URACE runtime state and submits a task via the local API.
//
// Usage:
//   npm install
//   URACE_TOKEN=<your-token> node agents/starter.js

const URACE_BASE = process.env.URACE_BASE ?? "http://127.0.0.1:7400";
const URACE_TOKEN = process.env.URACE_TOKEN ?? "";

async function getStatus() {
  const res = await fetch(`${URACE_BASE}/api/status`, {
    headers: { Authorization: `Bearer ${URACE_TOKEN}` },
  });
  if (!res.ok) throw new Error(`status ${res.status}`);
  return res.json();
}

async function synthesise(spec) {
  const res = await fetch(`${URACE_BASE}/api/solo`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${URACE_TOKEN}`,
    },
    body: JSON.stringify({ spec }),
  });
  if (!res.ok) throw new Error(`status ${res.status}`);
  const data = await res.json();
  return data.claim_id ?? "";
}

const status = await getStatus();
console.log(`cycle_count=${status.cycle_count ?? 0}`);
const claimId = await synthesise("Add a health-check endpoint that returns 200 OK.");
console.log(`claim_id=${claimId}`);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn creates_expected_files() {
        let dir = TempDir::new().unwrap();
        let scaffold = NodeScaffold;
        let created = scaffold.apply(dir.path()).unwrap();
        assert_eq!(created.len(), 2);
        assert!(dir.path().join("package.json").exists());
        assert!(dir.path().join("agents/starter.js").exists());
    }

    #[test]
    fn idempotent_on_second_call() {
        let dir = TempDir::new().unwrap();
        let scaffold = NodeScaffold;
        scaffold.apply(dir.path()).unwrap();
        let second = scaffold.apply(dir.path()).unwrap();
        assert!(second.is_empty());
    }
}
