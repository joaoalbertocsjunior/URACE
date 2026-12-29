//! Sprint 186 — TUI live event streaming tests.
//!
//! Verifies that handle_runtime_event updates App state immediately
//! without waiting for the 500ms tick.

use urace_tui::{App, TuiEvent};

#[test]
fn tui_work_queue_updates_on_event() {
    let (tx, _rx) = tokio::sync::broadcast::channel::<TuiEvent>(16);
    let (mut app, _sub) = App::with_event_channel(&tx);

    assert_eq!(app.work_queue.len(), 0, "work queue must start empty");

    app.handle_runtime_event(&TuiEvent::TaskDispatched {
        task_id: "task-tui-1".to_owned(),
        capability: "rust".to_owned(),
    });

    assert_eq!(
        app.work_queue.len(),
        1,
        "work queue must have 1 entry after TaskDispatched"
    );
    assert_eq!(app.work_queue[0].id, "task-tui-1");
    assert_eq!(app.work_queue[0].status, "dispatched");
}

#[test]
fn task_completed_updates_status() {
    let mut app = App::new();

    app.handle_runtime_event(&TuiEvent::TaskDispatched {
        task_id: "task-c1".to_owned(),
        capability: "python".to_owned(),
    });
    app.handle_runtime_event(&TuiEvent::TaskCompleted {
        task_id: "task-c1".to_owned(),
    });

    assert_eq!(app.work_queue[0].status, "completed");
}

#[test]
fn peer_events_update_network_count() {
    let mut app = App::new();

    app.handle_runtime_event(&TuiEvent::PeerConnected {
        peer_id: "peer-1".to_owned(),
    });
    app.handle_runtime_event(&TuiEvent::PeerConnected {
        peer_id: "peer-2".to_owned(),
    });
    assert_eq!(app.network.peer_count, 2);

    app.handle_runtime_event(&TuiEvent::PeerDropped {
        peer_id: "peer-1".to_owned(),
    });
    assert_eq!(app.network.peer_count, 1);
}

#[test]
fn settlement_failed_pushed_to_error_log() {
    let mut app = App::new();

    app.handle_runtime_event(&TuiEvent::SettlementFailed {
        reason: "timeout".to_owned(),
    });

    assert_eq!(app.error_log.len(), 1);
    assert!(app.error_log[0].contains("timeout"));
}

#[test]
fn work_queue_bounded_at_100() {
    let mut app = App::new();

    for i in 0..105 {
        app.handle_runtime_event(&TuiEvent::TaskDispatched {
            task_id: format!("task-{i}"),
            capability: "rust".to_owned(),
        });
    }

    assert_eq!(
        app.work_queue.len(),
        100,
        "work queue must be capped at 100"
    );
    // Oldest entries evicted — first entry should be task-5.
    assert_eq!(app.work_queue[0].id, "task-5");
}
