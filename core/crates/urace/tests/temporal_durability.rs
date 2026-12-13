use urace_adapters::temporal_workflow::{TemporalWorkflowAdapter, WorkflowStatus};
use urace::verification_guard::{clear_checkpoint, has_in_flight_checkpoint};

#[test]
fn temporal_no_host_returns_skipped() {
    let adapter = TemporalWorkflowAdapter::new(None, "test");
    let handle = adapter.start_workflow("wf-1", "{}");
    assert_eq!(handle.status, WorkflowStatus::Skipped);
}

#[test]
fn temporal_with_host_returns_running() {
    let adapter = TemporalWorkflowAdapter::new(Some("localhost:7233".into()), "test");
    let handle = adapter.start_workflow("wf-2", "{}");
    assert_eq!(handle.status, WorkflowStatus::Running);
}

#[test]
fn temporal_is_durable_only_with_host() {
    assert!(!TemporalWorkflowAdapter::new(None, "ns").is_durable());
    assert!(TemporalWorkflowAdapter::new(Some("h".into()), "ns").is_durable());
}

#[test]
fn verification_guard_no_checkpoint_by_default() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!has_in_flight_checkpoint(dir.path()));
}

#[test]
fn verification_guard_detects_and_clears_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cycle_in_flight.json"), "{}").unwrap();
    assert!(has_in_flight_checkpoint(dir.path()));
    clear_checkpoint(dir.path()).unwrap();
    assert!(!has_in_flight_checkpoint(dir.path()));
}
