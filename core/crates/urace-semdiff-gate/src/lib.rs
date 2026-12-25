//! Tree-sitter semantic diff gate. Classifies each change and sums a risk score.
//! Fails when total risk exceeds params.max_risk_score.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum GateDecision {
    Pass,
    Fail { reason: String, score: f32 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum ChangeClass {
    Renaming,
    FormattingOnly,
    ControlFlowChange,
    TypeChange,
    NewPublicApi,
    SignatureChange,
    Unclassified,
}

impl ChangeClass {
    pub fn weight(&self) -> f32 {
        match self {
            Self::Renaming => 0.1,
            Self::FormattingOnly => 0.0,
            Self::ControlFlowChange => 1.0,
            Self::TypeChange => 2.0,
            Self::NewPublicApi => 1.5,
            Self::SignatureChange => 2.5,
            Self::Unclassified => 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Change {
    pub file: PathBuf,
    pub class: ChangeClass,
    pub old_snippet: String,
    pub new_snippet: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SemdiffGateParams {
    pub max_risk_score: f32,
    pub per_file_max: f32,
    pub languages: Vec<String>,
    pub required_for_e3: bool,
}

impl Default for SemdiffGateParams {
    fn default() -> Self {
        Self {
            max_risk_score: 10.0,
            per_file_max: 5.0,
            languages: vec![
                "rust".into(),
                "python".into(),
                "js".into(),
                "go".into(),
            ],
            required_for_e3: true,
        }
    }
}

pub struct SemdiffGate {
    params: SemdiffGateParams,
}

impl SemdiffGate {
    pub fn new(params: SemdiffGateParams) -> Self {
        Self { params }
    }

    /// Compute AST-level diff between before/after snapshots.
    /// Returns (GateDecision, list of classified changes).
    pub async fn evaluate(
        &self,
        before: &Path,
        after: &Path,
    ) -> anyhow::Result<(GateDecision, Vec<Change>)> {
        let changes = self.classify_changes(before, after)?;
        let total_risk: f32 = changes.iter().map(|c| c.class.weight()).sum();

        if total_risk > self.params.max_risk_score {
            return Ok((
                GateDecision::Fail {
                    reason: format!(
                        "total risk {:.2} exceeds max {:.2}",
                        total_risk, self.params.max_risk_score
                    ),
                    score: total_risk,
                },
                changes,
            ));
        }
        Ok((GateDecision::Pass, changes))
    }

    fn classify_changes(&self, before: &Path, after: &Path) -> anyhow::Result<Vec<Change>> {
        let mut changes = Vec::new();

        for entry in walkdir(after)? {
            let rel = entry.strip_prefix(after).unwrap_or(&entry);
            let before_file = before.join(rel);
            let after_file = entry.clone();

            if after_file.extension().and_then(|e| e.to_str()) != Some("rs") {
                // Non-Rust files get Unclassified per change unit
                if before_file.exists() {
                    let before_src =
                        std::fs::read_to_string(&before_file).unwrap_or_default();
                    let after_src =
                        std::fs::read_to_string(&after_file).unwrap_or_default();
                    if before_src != after_src {
                        changes.push(Change {
                            file: rel.to_path_buf(),
                            class: ChangeClass::Unclassified,
                            old_snippet: before_src.chars().take(200).collect(),
                            new_snippet: after_src.chars().take(200).collect(),
                        });
                    }
                }
                continue;
            }

            let after_src = std::fs::read_to_string(&after_file).unwrap_or_default();
            let before_src = if before_file.exists() {
                std::fs::read_to_string(&before_file).unwrap_or_default()
            } else {
                String::new()
            };

            if before_src == after_src {
                continue;
            }

            let file_changes = classify_rust_diff(rel, &before_src, &after_src);
            changes.extend(file_changes);
        }
        Ok(changes)
    }
}

/// Walk a directory and return all files (not directories).
fn walkdir(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !root.exists() {
        return Ok(vec![]);
    }
    if root.is_file() {
        return Ok(vec![root.to_path_buf()]);
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            out.extend(walkdir(&path)?);
        } else {
            out.push(path);
        }
    }
    Ok(out)
}

/// Classify changes in a Rust file using tree-sitter.
fn classify_rust_diff(rel: &Path, before_src: &str, after_src: &str) -> Vec<Change> {
    // Whitespace-only change → FormattingOnly
    let before_stripped: String = before_src.split_whitespace().collect::<Vec<_>>().join(" ");
    let after_stripped: String = after_src.split_whitespace().collect::<Vec<_>>().join(" ");
    if before_stripped == after_stripped {
        return vec![Change {
            file: rel.to_path_buf(),
            class: ChangeClass::FormattingOnly,
            old_snippet: before_src.chars().take(200).collect(),
            new_snippet: after_src.chars().take(200).collect(),
        }];
    }

    // Parse both with tree-sitter-rust and classify
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&tree_sitter_rust::language()).is_err() {
        return vec![Change {
            file: rel.to_path_buf(),
            class: ChangeClass::Unclassified,
            old_snippet: before_src.chars().take(200).collect(),
            new_snippet: after_src.chars().take(200).collect(),
        }];
    }

    let before_tree = parser.parse(before_src, None);
    // Re-create parser because parse() borrows it mutably in some versions
    let mut parser2 = tree_sitter::Parser::new();
    let _ = parser2.set_language(&tree_sitter_rust::language());
    let after_tree = parser2.parse(after_src, None);

    match (before_tree, after_tree) {
        (Some(bt), Some(at)) => {
            let class = classify_tree_diff(&bt, &at, before_src, after_src);
            vec![Change {
                file: rel.to_path_buf(),
                class,
                old_snippet: before_src.chars().take(200).collect(),
                new_snippet: after_src.chars().take(200).collect(),
            }]
        }
        _ => vec![Change {
            file: rel.to_path_buf(),
            class: ChangeClass::Unclassified,
            old_snippet: before_src.chars().take(200).collect(),
            new_snippet: after_src.chars().take(200).collect(),
        }],
    }
}

/// Heuristic tree-diff classification — walks the top-level nodes.
fn classify_tree_diff(
    before: &tree_sitter::Tree,
    after: &tree_sitter::Tree,
    before_src: &str,
    after_src: &str,
) -> ChangeClass {
    let before_pubs = count_pub_items(before, before_src);
    let after_pubs = count_pub_items(after, after_src);

    if after_pubs > before_pubs {
        return ChangeClass::NewPublicApi;
    }

    let before_cf = count_control_flow(before, before_src);
    let after_cf = count_control_flow(after, after_src);
    if after_cf != before_cf {
        return ChangeClass::ControlFlowChange;
    }

    let before_sigs = collect_fn_signatures(before, before_src);
    let after_sigs = collect_fn_signatures(after, after_src);
    if before_sigs != after_sigs {
        // If only names changed: Renaming; if params changed: SignatureChange
        let before_names: Vec<_> = before_sigs.iter().map(|(n, _)| n).collect();
        let after_names: Vec<_> = after_sigs.iter().map(|(n, _)| n).collect();
        if before_names != after_names {
            return ChangeClass::Renaming;
        }
        return ChangeClass::SignatureChange;
    }

    ChangeClass::Unclassified
}

fn count_pub_items(tree: &tree_sitter::Tree, src: &str) -> usize {
    let src_bytes = src.as_bytes();
    let root = tree.root_node();
    let mut count = 0;
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind().contains("function_item")
            || child.kind().contains("struct_item")
            || child.kind().contains("enum_item")
            || child.kind().contains("trait_item")
        {
            if let Ok(text) = child.utf8_text(src_bytes) {
                if text.trim_start().starts_with("pub") {
                    count += 1;
                }
            }
        }
    }
    count
}

fn count_control_flow(tree: &tree_sitter::Tree, src: &str) -> usize {
    let src_bytes = src.as_bytes();
    let root = tree.root_node();
    fn recurse(node: tree_sitter::Node, _src: &[u8], count: &mut usize) {
        let kind = node.kind();
        if kind == "if_expression"
            || kind == "match_expression"
            || kind == "while_expression"
            || kind == "loop_expression"
            || kind == "for_expression"
        {
            *count += 1;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            recurse(child, _src, count);
        }
    }
    let mut c = 0;
    recurse(root, src_bytes, &mut c);
    c
}

fn collect_fn_signatures(tree: &tree_sitter::Tree, src: &str) -> Vec<(String, String)> {
    let src_bytes = src.as_bytes();
    let root = tree.root_node();
    let mut sigs = Vec::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() == "function_item" {
            let name = child
                .child_by_field_name("name")
                .and_then(|n| n.utf8_text(src_bytes).ok())
                .unwrap_or("")
                .to_string();
            let params = child
                .child_by_field_name("parameters")
                .and_then(|n| n.utf8_text(src_bytes).ok())
                .unwrap_or("")
                .to_string();
            sigs.push((name, params));
        }
    }
    sigs
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, content).unwrap();
        p
    }

    #[test]
    fn pure_rename_classifies_as_renaming() {
        let before = "pub fn old_name(a: u32) -> u32 { a }";
        let after = "pub fn new_name(a: u32) -> u32 { a }";
        let changes = classify_rust_diff(Path::new("lib.rs"), before, after);
        assert!(!changes.is_empty());
        assert!(matches!(changes[0].class, ChangeClass::Renaming));
    }

    #[test]
    fn whitespace_only_diff_classifies_as_formatting_only() {
        let before = "pub fn foo(a: u32) -> u32 { a }";
        let after = "pub fn foo ( a: u32 ) -> u32 { a }";
        let changes = classify_rust_diff(Path::new("lib.rs"), before, after);
        assert!(!changes.is_empty());
        assert!(matches!(changes[0].class, ChangeClass::FormattingOnly));
    }

    #[test]
    fn early_return_added_classifies_as_control_flow() {
        let before = "pub fn bar(a: u32) -> u32 { a }";
        let after = "pub fn bar(a: u32) -> u32 { if a == 0 { return 0; } a }";
        let changes = classify_rust_diff(Path::new("lib.rs"), before, after);
        assert!(!changes.is_empty());
        assert!(matches!(changes[0].class, ChangeClass::ControlFlowChange));
    }

    #[tokio::test]
    async fn gate_fails_when_risk_exceeds_threshold() {
        let dir = TempDir::new().unwrap();
        let before_dir = dir.path().join("before");
        let after_dir = dir.path().join("after");
        std::fs::create_dir_all(&before_dir).unwrap();
        std::fs::create_dir_all(&after_dir).unwrap();

        // Write many risky changes (SignatureChange = 2.5 each)
        for i in 0..6 {
            write_file(
                &before_dir,
                &format!("f{}.rs", i),
                &format!("pub fn foo{}(a: u32) {{}}", i),
            );
            write_file(
                &after_dir,
                &format!("f{}.rs", i),
                &format!("pub fn foo{}(a: u32, b: u32) {{}}", i),
            );
        }

        let gate = SemdiffGate::new(SemdiffGateParams {
            max_risk_score: 5.0,
            ..Default::default()
        });
        let (decision, _) = gate.evaluate(&before_dir, &after_dir).await.unwrap();
        assert!(
            matches!(decision, GateDecision::Fail { .. }),
            "should fail when total risk exceeds threshold"
        );
    }
}
