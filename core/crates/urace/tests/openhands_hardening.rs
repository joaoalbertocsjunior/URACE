//! Cycle 32 — OpenHands Hardening integration tests (Sprints 246–248).

use urace_executor::{
    BaselineBranchIsolator, ChangeType, FileChange, IsolationStatus, LayerDiffEnforcer,
    NativeFallbackExecutor, NativeTask,
};

// ── Sprint 246: layer-diff enforcement ───────────────────────────────────────

#[test]
fn layer_diff_allows_src_changes() {
    let enforcer = LayerDiffEnforcer::new(vec!["src/".into(), "tests/".into()]);
    let changes = vec![
        FileChange {
            path: "src/lib.rs".into(),
            change_type: ChangeType::Modified,
        },
        FileChange {
            path: "tests/integration.rs".into(),
            change_type: ChangeType::Added,
        },
    ];
    let result = enforcer.enforce(&changes);
    assert_eq!(result.allowed.len(), 2);
    assert_eq!(result.rejected.len(), 0);
}

#[test]
fn layer_diff_rejects_docs_changes() {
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
fn layer_diff_detects_protected_layer() {
    let changes = vec![
        FileChange {
            path: ".github/workflows/ci.yml".into(),
            change_type: ChangeType::Modified,
        },
        FileChange {
            path: "state/state.json".into(),
            change_type: ChangeType::Modified,
        },
        FileChange {
            path: "scripts/deploy.sh".into(),
            change_type: ChangeType::Added,
        },
    ];
    assert!(LayerDiffEnforcer::touches_protected_layer(&changes));
}

#[test]
fn layer_diff_empty_changes_all_allowed() {
    let enforcer = LayerDiffEnforcer::new(vec!["src/".into()]);
    let result = enforcer.enforce(&[]);
    assert_eq!(result.allowed.len(), 0);
    assert_eq!(result.rejected.len(), 0);
}

// ── Sprint 247: baseline isolation ───────────────────────────────────────────

#[test]
fn isolation_clean_on_matching_branch() {
    let isolator = BaselineBranchIsolator::new("main");
    let check = isolator.check("main", vec![]);
    assert_eq!(check.status, IsolationStatus::Clean);
}

#[test]
fn isolation_dirty_on_dirty_files() {
    let isolator = BaselineBranchIsolator::new("main");
    let check = isolator.check("main", vec!["src/lib.rs".into()]);
    assert_eq!(check.status, IsolationStatus::DirtyWorkingTree);
}

#[test]
fn isolation_mismatch_on_wrong_branch() {
    let isolator = BaselineBranchIsolator::new("main");
    let check = isolator.check("feature/new-thing", vec![]);
    assert_eq!(check.status, IsolationStatus::BaselineMismatch);
}

#[test]
fn is_isolated_true_only_when_clean() {
    let isolator = BaselineBranchIsolator::new("main");

    let clean = isolator.check("main", vec![]);
    assert!(BaselineBranchIsolator::is_isolated(&clean));

    let dirty = isolator.check("main", vec!["foo.rs".into()]);
    assert!(!BaselineBranchIsolator::is_isolated(&dirty));

    let mismatch = isolator.check("other", vec![]);
    assert!(!BaselineBranchIsolator::is_isolated(&mismatch));
}

// ── Sprint 248: native fallback executor ─────────────────────────────────────

#[test]
fn native_fallback_runs_echo_command() {
    let task = NativeTask {
        task_id: "test-echo".into(),
        argv: vec![],
        command: "echo hello".into(),
        working_dir: None,
        timeout_secs: 10,
    };
    let result = NativeFallbackExecutor::execute(&task);
    assert!(result.success);
    assert_eq!(result.exit_code, 0);
    assert!(result.stdout.contains("hello"));
}

#[test]
fn native_fallback_captures_exit_code() {
    let task = NativeTask {
        task_id: "test-exit1".into(),
        argv: vec![],
        command: "exit 1".into(),
        working_dir: None,
        timeout_secs: 10,
    };
    let result = NativeFallbackExecutor::execute(&task);
    assert!(!result.success);
    assert_eq!(result.exit_code, 1);
}

#[test]
fn should_fallback_true_when_no_env() {
    // Remove OPENHANDS_URL from env to simulate absence.
    // Safety: single-threaded test; env manipulation is acceptable here.
    std::env::remove_var("OPENHANDS_URL");
    assert!(NativeFallbackExecutor::should_fallback());
}
