//! Baseline branch isolation — ensures executor work starts from a known-clean baseline.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationStatus {
    Clean,
    DirtyWorkingTree,
    UnknownBranch,
    BaselineMismatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsolationCheck {
    pub status: IsolationStatus,
    pub current_branch: String,
    pub baseline_branch: String,
    pub dirty_files: Vec<String>,
}

pub struct BaselineBranchIsolator {
    pub baseline_branch: String,
}

impl BaselineBranchIsolator {
    pub fn new(baseline_branch: impl Into<String>) -> Self {
        BaselineBranchIsolator {
            baseline_branch: baseline_branch.into(),
        }
    }

    /// Check isolation using the provided dirty_files and current_branch (injected for testability).
    ///
    /// Logic:
    /// - non-empty dirty_files → `DirtyWorkingTree`
    /// - current_branch != baseline_branch → `BaselineMismatch`
    /// - otherwise → `Clean`
    pub fn check(&self, current_branch: &str, dirty_files: Vec<String>) -> IsolationCheck {
        let status = if !dirty_files.is_empty() {
            IsolationStatus::DirtyWorkingTree
        } else if current_branch != self.baseline_branch {
            IsolationStatus::BaselineMismatch
        } else {
            IsolationStatus::Clean
        };

        IsolationCheck {
            status,
            current_branch: current_branch.to_string(),
            baseline_branch: self.baseline_branch.clone(),
            dirty_files,
        }
    }

    /// Returns true only when status is `Clean`.
    pub fn is_isolated(check: &IsolationCheck) -> bool {
        check.status == IsolationStatus::Clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_when_matching_branch_no_dirty() {
        let isolator = BaselineBranchIsolator::new("main");
        let check = isolator.check("main", vec![]);
        assert_eq!(check.status, IsolationStatus::Clean);
        assert!(BaselineBranchIsolator::is_isolated(&check));
    }

    #[test]
    fn dirty_working_tree_when_files_present() {
        let isolator = BaselineBranchIsolator::new("main");
        let check = isolator.check("main", vec!["src/lib.rs".into()]);
        assert_eq!(check.status, IsolationStatus::DirtyWorkingTree);
        assert!(!BaselineBranchIsolator::is_isolated(&check));
    }

    #[test]
    fn baseline_mismatch_on_wrong_branch() {
        let isolator = BaselineBranchIsolator::new("main");
        let check = isolator.check("feature/foo", vec![]);
        assert_eq!(check.status, IsolationStatus::BaselineMismatch);
        assert!(!BaselineBranchIsolator::is_isolated(&check));
    }
}
