//! Persistent operator-defined goal template store.
//!
//! Templates are stored in `state/goal_templates.jsonl` as append-only JSONL.
//! Each row: `{name, intent, created_at_unix}`.

use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A named intent template saved by the operator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorTemplate {
    pub name: String,
    pub intent: String,
    pub created_at_unix: u64,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct TemplateStore {
    path: PathBuf,
}

impl TemplateStore {
    pub fn open(state_dir: &Path) -> Self {
        TemplateStore {
            path: state_dir.join("goal_templates.jsonl"),
        }
    }

    /// Persist a new template.  Duplicate names are allowed; `get` returns the last one.
    pub fn add(&self, name: &str, intent: &str) -> std::io::Result<()> {
        let entry = OperatorTemplate {
            name: name.to_owned(),
            intent: intent.to_owned(),
            created_at_unix: now_unix(),
        };
        let line = serde_json::to_string(&entry)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "{line}")
    }

    /// Return the most recently added template with `name`, or `None`.
    pub fn get(&self, name: &str) -> std::io::Result<Option<OperatorTemplate>> {
        Ok(self.list()?.into_iter().rev().find(|t| t.name == name))
    }

    /// Return all templates in insertion order.
    pub fn list(&self) -> std::io::Result<Vec<OperatorTemplate>> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(t) = serde_json::from_str::<OperatorTemplate>(line) {
                out.push(t);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_template_persisted_and_retrieved() {
        let dir = tempfile::tempdir().unwrap();
        let store = TemplateStore::open(dir.path());

        store
            .add("add-docstring", "Add /// doc comment to format_output()")
            .unwrap();
        store
            .add("add-tests", "Add unit tests to parser module")
            .unwrap();

        let retrieved = store
            .get("add-docstring")
            .unwrap()
            .expect("template must be retrievable after add");
        assert_eq!(retrieved.name, "add-docstring");
        assert_eq!(retrieved.intent, "Add /// doc comment to format_output()");
        assert!(retrieved.created_at_unix > 0);

        let all = store.list().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "add-docstring");
        assert_eq!(all[1].name, "add-tests");
    }

    #[test]
    fn get_missing_template_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = TemplateStore::open(dir.path());
        assert!(store.get("nonexistent").unwrap().is_none());
    }

    #[test]
    fn duplicate_name_get_returns_last() {
        let dir = tempfile::tempdir().unwrap();
        let store = TemplateStore::open(dir.path());
        store.add("fix-lint", "Fix all clippy warnings").unwrap();
        store
            .add("fix-lint", "Fix all clippy warnings and add missing docs")
            .unwrap();
        let t = store.get("fix-lint").unwrap().unwrap();
        assert!(
            t.intent.contains("missing docs"),
            "must return the last entry"
        );
    }
}
