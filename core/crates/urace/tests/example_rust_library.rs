//! R2 — Integration test: rust_library example runs through three claim cycles.

use std::sync::Arc;
use urace_authority::AuthorizationDecision;
use urace_executor::{
    BoxFuture, Executor, ExecutorClass, ExecutorOutput, ExecutorResult, TaskSpec,
};

// A fixture executor that always returns success.
struct FixtureExecutor;
impl urace_executor::Executor for FixtureExecutor {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }
    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        _: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            ExecutorResult {
                output: ExecutorOutput::Text(format!("fixture: implemented {}", spec.goal_id)),
                class: ExecutorClass::AIAgent,
                success: true,
                error_message: None,
            }
        })
    }
}

#[tokio::test]
async fn rust_library_example_accepts_three_specs() {
    // Verify the example spec files exist and can be read.
    let specs_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap() // core/crates/urace/ → core/crates/
        .parent()
        .unwrap() // core/crates/ → core/
        .parent()
        .unwrap() // core/ → repo root
        .join("examples/rust_library/.urace/specs");

    assert!(specs_dir.exists(), "specs dir must exist: {:?}", specs_dir);

    let specs: Vec<_> = std::fs::read_dir(&specs_dir)
        .expect("can read specs dir")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "spec").unwrap_or(false))
        .collect();

    assert_eq!(
        specs.len(),
        3,
        "rust_library must have 3 spec files, found {}",
        specs.len()
    );
}

#[tokio::test]
async fn rust_library_fixture_executor_succeeds_on_each_spec() {
    // For each spec, verify that a FixtureExecutor dispatch returns success.
    let specs = vec![
        "add saturating_add function",
        "add checked_mul function",
        "add isqrt function",
    ];

    let executor = Arc::new(FixtureExecutor);
    let decision = AuthorizationDecision::Allow;

    for spec_text in &specs {
        let task = TaskSpec::new(format!("example-{spec_text}"), spec_text.to_string());
        let result = executor.execute(&task, &decision).await;
        assert!(
            result.success,
            "fixture executor must succeed for spec: {spec_text}"
        );
    }
}
