//! Layer-diff enforcement — validates that executor output only touches allowed file layers.

use serde::{Deserialize, Serialize};

/// A file change produced by an executor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub change_type: ChangeType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeType {
    Added,
    Modified,
    Deleted,
}

/// Result of enforcing layer constraints on a diff.
#[derive(Debug)]
pub struct EnforcementResult {
    pub allowed: Vec<FileChange>,
    pub rejected: Vec<FileChange>,
}

/// Enforces that file changes only touch layers permitted by the goal scope.
pub struct LayerDiffEnforcer {
    /// Allowed path prefixes (e.g. ["src/", "tests/"]).
    pub allowed_prefixes: Vec<String>,
}

/// Protected path prefixes that must never be modified by executor output.
const PROTECTED_PREFIXES: &[&str] = &["docs/", ".github/", "state/", "scripts/"];

impl LayerDiffEnforcer {
    pub fn new(allowed_prefixes: Vec<String>) -> Self {
        LayerDiffEnforcer { allowed_prefixes }
    }

    /// Returns an `EnforcementResult` partitioning changes into allowed and rejected.
    /// A change is allowed if its path starts with at least one of the allowed prefixes.
    pub fn enforce(&self, changes: &[FileChange]) -> EnforcementResult {
        let mut allowed = Vec::new();
        let mut rejected = Vec::new();

        for change in changes {
            let permitted = self
                .allowed_prefixes
                .iter()
                .any(|prefix| change.path.starts_with(prefix.as_str()));

            if permitted {
                allowed.push(change.clone());
            } else {
                rejected.push(change.clone());
            }
        }

        EnforcementResult { allowed, rejected }
    }

    /// Returns true if any change touches a protected path (docs/, .github/, state/, scripts/).
    pub fn touches_protected_layer(changes: &[FileChange]) -> bool {
        changes
            .iter()
            .any(|c| PROTECTED_PREFIXES.iter().any(|p| c.path.starts_with(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforce_allows_permitted_prefix() {
        let enforcer = LayerDiffEnforcer::new(vec!["src/".into(), "tests/".into()]);
        let changes = vec![
            FileChange {
                path: "src/lib.rs".into(),
                change_type: ChangeType::Modified,
            },
            FileChange {
                path: "tests/foo.rs".into(),
                change_type: ChangeType::Added,
            },
        ];
        let result = enforcer.enforce(&changes);
        assert_eq!(result.allowed.len(), 2);
        assert_eq!(result.rejected.len(), 0);
    }

    #[test]
    fn enforce_rejects_disallowed_prefix() {
        let enforcer = LayerDiffEnforcer::new(vec!["src/".into()]);
        let changes = vec![FileChange {
            path: "docs/QUICKSTART.md".into(),
            change_type: ChangeType::Modified,
        }];
        let result = enforcer.enforce(&changes);
        assert_eq!(result.allowed.len(), 0);
        assert_eq!(result.rejected.len(), 1);
    }

    #[test]
    fn touches_protected_layer_detects_docs() {
        let changes = vec![FileChange {
            path: "docs/README.md".into(),
            change_type: ChangeType::Modified,
        }];
        assert!(LayerDiffEnforcer::touches_protected_layer(&changes));
    }

    #[test]
    fn touches_protected_layer_false_for_src() {
        let changes = vec![FileChange {
            path: "src/main.rs".into(),
            change_type: ChangeType::Modified,
        }];
        assert!(!LayerDiffEnforcer::touches_protected_layer(&changes));
    }
}
