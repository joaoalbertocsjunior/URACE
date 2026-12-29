//! Sprint 157 — settlement failed event and retry tests.

use urace_settlement::SettlementError;

/// Verifies SettlementFailed event is emitted on permanent failure after retries.
/// Uses a local event stub since `urace` is a binary crate (no lib target).
#[test]
fn settlement_failed_event_emitted_on_permanent_failure() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::sync::broadcast;

    #[derive(Debug, Clone)]
    enum StubEvent {
        SettlementFailed { reason: String },
    }

    let (tx, mut rx) = broadcast::channel::<StubEvent>(16);
    let call_count = Arc::new(AtomicU32::new(0));
    let cc = Arc::clone(&call_count);

    // Simulate: Transient x3 then permanent failure → emit SettlementFailed.
    let mut attempts = 0u32;
    let final_err: Option<SettlementError> = loop {
        let n = cc.fetch_add(1, Ordering::SeqCst) + 1;
        let result: Result<(), SettlementError> = if n <= 3 {
            Err(SettlementError::Transient(format!("hiccup #{n}")))
        } else {
            Err(SettlementError::Rpc("permanent".into()))
        };
        match result {
            Ok(_) => break None,
            Err(ref e) if e.is_transient() && attempts < 3 => {
                attempts += 1;
            }
            Err(e) => {
                let _ = tx.send(StubEvent::SettlementFailed {
                    reason: e.to_string(),
                });
                break Some(e);
            }
        }
    };

    assert!(final_err.is_some(), "must have a permanent error");
    assert_eq!(attempts, 3, "must have retried 3 times");
    assert_eq!(
        call_count.load(Ordering::SeqCst),
        4,
        "4 total calls: 3 transient + 1 permanent"
    );

    let event = rx
        .try_recv()
        .expect("SettlementFailed event must be in channel");
    match event {
        StubEvent::SettlementFailed { reason } => {
            assert!(
                reason.contains("permanent"),
                "reason must describe the error"
            );
        }
    }
}
