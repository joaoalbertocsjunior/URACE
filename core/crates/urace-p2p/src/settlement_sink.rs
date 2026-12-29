//! Abstraction that lets the P2P layer emit settlement-relevant events
//! without depending on a specific settlement implementation.
//!
//! The trait is implemented by the binary crate (`urace`) with a real
//! `SettlementSinkAdapter` that wraps `urace-settlement`.  Within `urace-p2p`
//! itself only `NoopSettlementSink` is used so the crate stays settlement-free.

use std::sync::Arc;

/// Receiver of P2P settlement events.
///
/// Callers obtain `Arc<dyn SettlementSink>` from their wiring layer and pass it
/// into the P2P structs that need to emit credits.  The binary wires the real
/// settlement adapter; tests and the P2P crate itself use `NoopSettlementSink`.
pub trait SettlementSink: Send + Sync {
    /// A relay peer earned a credit for forwarding a completed task.
    fn on_relay_credited(&self, peer_id: &str, amount_units: u64);

    /// A bootstrap peer earned a one-time introduction reward.
    fn on_bootstrap_credited(&self, peer_id: &str, amount_units: u64);

    /// A peer earned an economic entitlement for an accepted contribution.
    fn on_entitlement_earned(&self, peer_id: &str, entitlement_id: &str, amount_units: u64);
}

/// No-op sink used in tests and when settlement is not configured.
pub struct NoopSettlementSink;

impl SettlementSink for NoopSettlementSink {
    fn on_relay_credited(&self, _peer_id: &str, _amount_units: u64) {}
    fn on_bootstrap_credited(&self, _peer_id: &str, _amount_units: u64) {}
    fn on_entitlement_earned(&self, _peer_id: &str, _entitlement_id: &str, _amount_units: u64) {}
}

/// Convenience constructor for the noop sink wrapped in `Arc`.
pub fn noop_sink() -> Arc<dyn SettlementSink> {
    Arc::new(NoopSettlementSink)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Capturing sink that records total credits for assertion in tests.
    struct CaptureSink {
        relay_total: AtomicU64,
        bootstrap_total: AtomicU64,
        entitlement_total: AtomicU64,
    }

    impl CaptureSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                relay_total: AtomicU64::new(0),
                bootstrap_total: AtomicU64::new(0),
                entitlement_total: AtomicU64::new(0),
            })
        }
    }

    impl SettlementSink for CaptureSink {
        fn on_relay_credited(&self, _peer_id: &str, amount_units: u64) {
            self.relay_total.fetch_add(amount_units, Ordering::Relaxed);
        }
        fn on_bootstrap_credited(&self, _peer_id: &str, amount_units: u64) {
            self.bootstrap_total
                .fetch_add(amount_units, Ordering::Relaxed);
        }
        fn on_entitlement_earned(&self, _peer_id: &str, _entitlement_id: &str, amount_units: u64) {
            self.entitlement_total
                .fetch_add(amount_units, Ordering::Relaxed);
        }
    }

    #[test]
    fn noop_sink_compiles_and_is_callable() {
        let sink = noop_sink();
        sink.on_relay_credited("peer-a", 50_000);
        sink.on_bootstrap_credited("peer-b", 10_000_000_000);
        sink.on_entitlement_earned("peer-c", "ent-1", 1_000);
    }

    #[test]
    fn capture_sink_accumulates_credits() {
        let sink = CaptureSink::new();
        sink.on_relay_credited("peer-a", 50_000);
        sink.on_relay_credited("peer-a", 25_000);
        sink.on_bootstrap_credited("peer-b", 10_000_000_000);
        sink.on_entitlement_earned("peer-c", "ent-1", 1_000);

        assert_eq!(sink.relay_total.load(Ordering::Relaxed), 75_000);
        assert_eq!(sink.bootstrap_total.load(Ordering::Relaxed), 10_000_000_000);
        assert_eq!(sink.entitlement_total.load(Ordering::Relaxed), 1_000);
    }

    #[test]
    fn noop_sink_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<NoopSettlementSink>();
    }
}
