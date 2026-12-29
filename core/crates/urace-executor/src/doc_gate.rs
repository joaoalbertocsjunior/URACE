//! Q7 — Documentation-completeness gate.
//! Requires new public items in the diff to have ///-docs.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocGateParams {
    #[serde(default = "default_true")]
    pub require_docs_on_new_pub_items: bool,
    #[serde(default = "default_min_doc_lines")]
    pub min_doc_lines_per_pub_item: u32,
    #[serde(default = "default_true")]
    pub check_intradoc_links: bool,
    #[serde(default = "default_true")]
    pub required_for_e3: bool,
}
fn default_true() -> bool {
    true
}
fn default_min_doc_lines() -> u32 {
    2
}
impl Default for DocGateParams {
    fn default() -> Self {
        Self {
            require_docs_on_new_pub_items: true,
            min_doc_lines_per_pub_item: 2,
            check_intradoc_links: true,
            required_for_e3: true,
        }
    }
}

pub struct DocGate {
    params: DocGateParams,
}

impl DocGate {
    pub fn new(params: DocGateParams) -> Self {
        Self { params }
    }

    pub async fn evaluate(
        &self,
        workspace: &Path,
        diff_files: &[PathBuf],
    ) -> anyhow::Result<GateOutcome> {
        if self.params.require_docs_on_new_pub_items {
            for file in diff_files {
                if file.extension().map(|e| e == "rs").unwrap_or(false) {
                    if let Ok(src) = std::fs::read_to_string(file) {
                        if let Some(issue) = check_undocumented_pub_items(
                            &src,
                            self.params.min_doc_lines_per_pub_item,
                        ) {
                            return Ok(GateOutcome::Fail {
                                reason: format!(
                                    "undocumented public item in {}: {}",
                                    file.display(),
                                    issue
                                ),
                                score: 0.0,
                            });
                        }
                    }
                }
            }
        }
        if self.params.check_intradoc_links {
            let out = tokio::process::Command::new("cargo")
                .args(["rustdoc", "--", "-D", "rustdoc::broken_intra_doc_links"])
                .current_dir(workspace)
                .output()
                .await;
            if let Ok(o) = out {
                if !o.status.success() {
                    return Ok(GateOutcome::Fail {
                        reason: format!(
                            "broken intra-doc links: {}",
                            String::from_utf8_lossy(&o.stderr)
                                .chars()
                                .take(300)
                                .collect::<String>()
                        ),
                        score: 0.0,
                    });
                }
            }
        }
        Ok(GateOutcome::Pass)
    }
}

/// Returns an issue description if a public item lacks sufficient docs.
fn check_undocumented_pub_items(src: &str, min_lines: u32) -> Option<String> {
    let lines: Vec<&str> = src.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        // Check for public items (pub fn, pub struct, pub enum, pub trait, pub type, pub const)
        if trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub struct ")
            || trimmed.starts_with("pub enum ")
            || trimmed.starts_with("pub trait ")
            || trimmed.starts_with("pub type ")
            || trimmed.starts_with("pub const ")
        {
            // Look for doc comment lines before this item
            let doc_lines = count_preceding_doc_lines(&lines, i);
            if doc_lines < min_lines {
                return Some(format!(
                    "'{}' has {} doc lines (need {})",
                    trimmed, doc_lines, min_lines
                ));
            }
        }
    }
    None
}

fn count_preceding_doc_lines(lines: &[&str], item_idx: usize) -> u32 {
    let mut count = 0u32;
    if item_idx == 0 {
        return 0;
    }
    let mut i = item_idx - 1;
    loop {
        let t = lines[i].trim();
        if t.starts_with("///") || t.starts_with("//!") {
            count += 1;
        } else if t.starts_with("#[") || t.is_empty() {
            // attribute or empty line, skip
        } else {
            break;
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pub_fn_without_doc_fails() {
        let src = "pub fn foo() {}";
        assert!(check_undocumented_pub_items(src, 2).is_some());
    }

    #[test]
    fn pub_fn_with_two_line_doc_passes() {
        let src = "/// First line.\n/// Second line.\npub fn foo() {}";
        assert!(check_undocumented_pub_items(src, 2).is_none());
    }
}
