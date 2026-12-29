//! A12 — Go starter scaffold.

use super::{write_if_absent, Scaffold};
use std::path::{Path, PathBuf};

pub struct GoScaffold;

impl Scaffold for GoScaffold {
    fn lang_name(&self) -> &'static str {
        "go"
    }

    fn apply(&self, project_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
        let mut created = Vec::new();

        let gomod = project_dir.join("go.mod");
        if let Some(p) = write_if_absent(&gomod, GO_MOD)? {
            created.push(p);
        }

        let agent = project_dir.join("agents").join("starter.go");
        if let Some(p) = write_if_absent(&agent, STARTER_GO)? {
            created.push(p);
        }

        Ok(created)
    }
}

const GO_MOD: &str = "\
module urace-agent

go 1.22
";

const STARTER_GO: &str = r#"// URACE Go starter agent.
// Reads URACE runtime state and submits a task via the local API.
//
// Usage:
//   go run agents/starter.go

package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
)

func uraceBase() string {
	if v := os.Getenv("URACE_BASE"); v != "" {
		return v
	}
	return "http://127.0.0.1:7400"
}

func uraceToken() string { return os.Getenv("URACE_TOKEN") }

func getStatus() (map[string]any, error) {
	req, _ := http.NewRequest("GET", uraceBase()+"/api/status", nil)
	req.Header.Set("Authorization", "Bearer "+uraceToken())
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	var out map[string]any
	json.NewDecoder(resp.Body).Decode(&out)
	return out, nil
}

func synthesise(spec string) (string, error) {
	body, _ := json.Marshal(map[string]string{"spec": spec})
	req, _ := http.NewRequest("POST", uraceBase()+"/api/solo", bytes.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+uraceToken())
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	var out map[string]string
	json.NewDecoder(resp.Body).Decode(&out)
	return out["claim_id"], nil
}

func main() {
	status, err := getStatus()
	if err != nil {
		fmt.Fprintln(os.Stderr, "error:", err)
		os.Exit(1)
	}
	fmt.Printf("cycle_count=%v\n", status["cycle_count"])

	claimID, err := synthesise("Add a health-check endpoint that returns 200 OK.")
	if err != nil {
		fmt.Fprintln(os.Stderr, "synthesise error:", err)
		os.Exit(1)
	}
	fmt.Printf("claim_id=%s\n", claimID)
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn creates_expected_files() {
        let dir = TempDir::new().unwrap();
        let scaffold = GoScaffold;
        let created = scaffold.apply(dir.path()).unwrap();
        assert_eq!(created.len(), 2);
        assert!(dir.path().join("go.mod").exists());
        assert!(dir.path().join("agents/starter.go").exists());
    }

    #[test]
    fn idempotent_on_second_call() {
        let dir = TempDir::new().unwrap();
        let scaffold = GoScaffold;
        scaffold.apply(dir.path()).unwrap();
        let second = scaffold.apply(dir.path()).unwrap();
        assert!(second.is_empty());
    }
}
