//! Test utilities for P2P integration tests.
//!
//! Available under `cfg(any(test, feature = "p2p_integration_test"))`.

use crate::p2p_service::P2PService;

/// Poll until `service.status().peer_count >= min_count` or `timeout_secs` elapses.
///
/// Returns `Ok(())` as soon as the condition is met, `Err("timeout")` otherwise.
/// Uses 50 ms polling intervals to avoid busy-waiting.
pub async fn wait_for_peer_count(
    service: &P2PService,
    min_count: usize,
    timeout_secs: u64,
) -> Result<(), &'static str> {
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    loop {
        if service.status().peer_count >= min_count {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err("timeout waiting for peers");
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}
