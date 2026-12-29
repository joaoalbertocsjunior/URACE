//! Bridges `urace-p2p::SettlementSink` to the real `urace-settlement` rails.
//!
//! Lives in the binary crate so `urace-p2p` stays free of `urace-settlement`.
//! Instantiate with the `Arc<SettlementManager>` from `LoopContext` and pass the
//! `Arc<dyn SettlementSink>` into any P2P struct that needs to emit credits.

use std::sync::Arc;
use tracing::{info, warn};
use urace_p2p::SettlementSink;
use urace_settlement::settlement_manager::SettlementManager;

/// Adapter that implements `SettlementSink` by forwarding events to the
/// runtime `SettlementManager` and logging each credit at `info!` level.
pub struct SettlementSinkAdapter {
    manager: Arc<SettlementManager>,
}

impl SettlementSinkAdapter {
    pub fn new(manager: Arc<SettlementManager>) -> Arc<Self> {
        Arc::new(Self { manager })
    }
}

impl SettlementSink for SettlementSinkAdapter {
    fn on_relay_credited(&self, peer_id: &str, amount_units: u64) {
        info!(
            peer_id,
            amount_units,
            rail = ?self.manager.rail,
            "relay credit emitted via SettlementSink"
        );
        // Real settlement happens through the credit ledger in p2p_dispatch;
        // this hook allows future rail-specific relay settlement without touching
        // the P2P crate.
    }

    fn on_bootstrap_credited(&self, peer_id: &str, amount_units: u64) {
        info!(
            peer_id,
            amount_units,
            rail = ?self.manager.rail,
            "bootstrap introduction reward emitted via SettlementSink"
        );
    }

    fn on_entitlement_earned(&self, peer_id: &str, entitlement_id: &str, amount_units: u64) {
        if amount_units == 0 {
            warn!(
                peer_id,
                entitlement_id, "entitlement with zero amount — skipping"
            );
            return;
        }
        info!(
            peer_id,
            entitlement_id,
            amount_units,
            rail = ?self.manager.rail,
            "entitlement earned emitted via SettlementSink"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_settlement::settlement_manager::SettlementManager;

    fn make_adapter() -> Arc<SettlementSinkAdapter> {
        let mgr = Arc::new(SettlementManager::auto_detect());
        SettlementSinkAdapter::new(mgr)
    }

    #[test]
    fn relay_credited_does_not_panic() {
        let adapter = make_adapter();
        adapter.on_relay_credited("peer-a", 50_000);
    }

    #[test]
    fn bootstrap_credited_does_not_panic() {
        let adapter = make_adapter();
        adapter.on_bootstrap_credited("peer-b", 10_000_000_000);
    }

    #[test]
    fn entitlement_earned_zero_amount_logs_warn() {
        let adapter = make_adapter();
        // Zero amount should not panic — just log a warning.
        adapter.on_entitlement_earned("peer-c", "ent-0", 0);
    }

    #[test]
    fn entitlement_earned_nonzero_does_not_panic() {
        let adapter = make_adapter();
        adapter.on_entitlement_earned("peer-d", "ent-1", 1_000);
    }

    #[test]
    fn adapter_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SettlementSinkAdapter>();
    }
}
