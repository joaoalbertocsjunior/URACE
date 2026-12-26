//! A10 — Headless browser tool (chromium) for executor use.

use std::path::Path;
use std::process::{Command, Stdio};
use urace_authority::AuthorizationDecision;
use super::{require_allow, ToolKind};

#[derive(Debug)]
pub struct BrowserOutput {
    pub content: String,
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("authority denied: {0}")]
    AuthDenied(String),
    #[error("browser invocation failed: {0}")]
    Invocation(String),
}

/// Headless Chromium browser tool.
pub struct BrowserTool;

impl BrowserTool {
    /// Fetch a URL in headless Chromium and return the page text.
    pub fn fetch_url(
        &self,
        sandbox_root: &Path,
        url: &str,
        decision: &AuthorizationDecision,
    ) -> Result<BrowserOutput, BrowserError> {
        require_allow(decision, ToolKind::Browser)
            .map_err(BrowserError::AuthDenied)?;

        let out = Command::new("chromium")
            .args([
                "--headless",
                "--no-sandbox",
                "--dump-dom",
                url,
            ])
            .current_dir(sandbox_root)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| BrowserError::Invocation(e.to_string()))?;

        Ok(BrowserOutput {
            content: String::from_utf8_lossy(&out.stdout).into_owned(),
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
        let tool = BrowserTool;
        let res = tool.fetch_url(
            Path::new("/tmp"),
            "https://example.com",
            &AuthorizationDecision::Deny("no".into()),
        );
        assert!(matches!(res.unwrap_err(), BrowserError::AuthDenied(_)));
    }
}
