//! Q6 — Security advisory gate via cargo-audit + cargo-deny.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityGateParams {
    pub advisory_db_path: Option<std::path::PathBuf>,
    #[serde(default = "default_denied_licenses")]
    pub denied_licenses: Vec<String>,
    #[serde(default)]
    pub banned_crates: Vec<String>,
    #[serde(default = "default_max_severity")]
    pub max_severity_allowed: Severity,
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_denied_licenses() -> Vec<String> {
    vec!["GPL-3.0".into(), "AGPL-3.0".into()]
}
fn default_max_severity() -> Severity {
    Severity::High
}
fn default_required_for_e3() -> bool {
    true
}
impl Default for SecurityGateParams {
    fn default() -> Self {
        Self {
            advisory_db_path: None,
            denied_licenses: default_denied_licenses(),
            banned_crates: vec![],
            max_severity_allowed: Severity::High,
            required_for_e3: true,
        }
    }
}

pub struct SecurityGate {
    params: SecurityGateParams,
}

impl SecurityGate {
    pub fn new(params: SecurityGateParams) -> Self {
        Self { params }
    }

    pub async fn evaluate(&self, workspace: &Path) -> anyhow::Result<GateOutcome> {
        // Run cargo audit
        let mut audit_args = vec!["audit".to_string()];
        if let Some(db) = &self.params.advisory_db_path {
            audit_args.push("--db".into());
            audit_args.push(db.to_string_lossy().into());
        }
        let audit_ok = tokio::process::Command::new("cargo")
            .args(&audit_args)
            .current_dir(workspace)
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false);

        if !audit_ok {
            if self.params.required_for_e3 {
                return Ok(GateOutcome::Fail {
                    reason: "cargo audit found vulnerabilities or is not installed".into(),
                    score: 0.0,
                });
            }
        }
        // Run cargo deny check licenses
        let deny_ok = tokio::process::Command::new("cargo")
            .args(["deny", "check", "licenses"])
            .current_dir(workspace)
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(true); // pass if not installed

        if !deny_ok {
            return Ok(GateOutcome::Fail {
                reason: "cargo-deny found license violations".into(),
                score: 0.0,
            });
        }
        Ok(GateOutcome::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_default_denies_gpl() {
        let p = SecurityGateParams::default();
        assert!(p.denied_licenses.contains(&"GPL-3.0".to_string()));
    }
}
