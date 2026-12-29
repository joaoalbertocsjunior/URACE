//! A12 — Rust starter scaffold.

use super::{write_if_absent, Scaffold};
use std::path::{Path, PathBuf};

pub struct RustScaffold;

impl Scaffold for RustScaffold {
    fn lang_name(&self) -> &'static str {
        "rust"
    }

    fn apply(&self, project_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
        let mut created = Vec::new();

        let cargo = project_dir.join("Cargo.toml");
        if let Some(p) = write_if_absent(&cargo, CARGO_TOML)? {
            created.push(p);
        }

        let agent = project_dir.join("agents").join("starter.rs");
        if let Some(p) = write_if_absent(&agent, STARTER_RS)? {
            created.push(p);
        }

        Ok(created)
    }
}

const CARGO_TOML: &str = r#"[package]
name = "urace-agent"
version = "0.1.0"
edition = "2021"

[dependencies]
reqwest = { version = "0.12", features = ["json"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
"#;

const STARTER_RS: &str = r#"//! URACE Rust starter agent.
//! Reads URACE runtime state and submits a task via the local API.
//!
//! Usage:
//!   URACE_TOKEN=<your-token> cargo run

use std::env;

fn urace_base() -> String {
    env::var("URACE_BASE").unwrap_or_else(|_| "http://127.0.0.1:7400".to_string())
}

fn urace_token() -> String {
    env::var("URACE_TOKEN").unwrap_or_default()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let base = urace_base();
    let token = urace_token();

    let status: serde_json::Value = client
        .get(format!("{base}/api/status"))
        .bearer_auth(&token)
        .send()
        .await?
        .json()
        .await?;
    println!("cycle_count={}", status["cycle_count"]);

    let result: serde_json::Value = client
        .post(format!("{base}/api/solo"))
        .bearer_auth(&token)
        .json(&serde_json::json!({
            "spec": "Add a health-check endpoint that returns 200 OK."
        }))
        .send()
        .await?
        .json()
        .await?;
    println!("claim_id={}", result["claim_id"]);

    Ok(())
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn creates_expected_files() {
        let dir = TempDir::new().unwrap();
        let scaffold = RustScaffold;
        let created = scaffold.apply(dir.path()).unwrap();
        assert_eq!(created.len(), 2);
        assert!(dir.path().join("Cargo.toml").exists());
        assert!(dir.path().join("agents/starter.rs").exists());
    }

    #[test]
    fn idempotent_on_second_call() {
        let dir = TempDir::new().unwrap();
        let scaffold = RustScaffold;
        scaffold.apply(dir.path()).unwrap();
        let second = scaffold.apply(dir.path()).unwrap();
        assert!(second.is_empty());
    }
}
