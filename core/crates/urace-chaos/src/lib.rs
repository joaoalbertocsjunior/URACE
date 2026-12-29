//! In-process network chaos shim for integration tests.
//! Injects partitions, latency, and packet drop between test nodes.
//! Zero cost when disabled: all checks are inline atomic loads.

use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc,
};

/// Basis points = 1/100th of 1%.  10_000 bps = 100% drop rate.
const BPS_DENOMINATOR: u32 = 10_000;

#[derive(Clone, Default)]
pub struct ChaosShim {
    partition: Arc<AtomicBool>,
    latency_ms: Arc<AtomicU64>,
    /// Drop rate in basis points (0–10_000).
    drop_rate_bps: Arc<AtomicU32>,
}

impl ChaosShim {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enable or disable a full network partition.
    pub fn partition(&self, on: bool) {
        self.partition.store(on, Ordering::Release);
    }

    pub fn is_partitioned(&self) -> bool {
        self.partition.load(Ordering::Acquire)
    }

    /// Set artificial latency per message (milliseconds).
    pub fn set_latency_ms(&self, ms: u64) {
        self.latency_ms.store(ms, Ordering::Release);
    }

    pub fn latency_ms(&self) -> u64 {
        self.latency_ms.load(Ordering::Acquire)
    }

    /// Set packet drop rate in basis points (0 = no drop, 10_000 = all dropped).
    pub fn set_drop_rate_bps(&self, bps: u32) {
        let clamped = bps.min(BPS_DENOMINATOR);
        self.drop_rate_bps.store(clamped, Ordering::Release);
    }

    pub fn drop_rate_bps(&self) -> u32 {
        self.drop_rate_bps.load(Ordering::Acquire)
    }

    /// Returns `true` if the message should be delivered (not dropped).
    /// Uses a deterministic pseudo-random check based on a counter to avoid
    /// importing a rand crate in this shim.
    pub fn should_deliver(&self, seq: u64) -> bool {
        if self.is_partitioned() {
            return false;
        }
        let bps = self.drop_rate_bps();
        if bps == 0 {
            return true;
        }
        // Deterministic LCG hash of seq to avoid rand dep.
        let h = seq
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let slot = (h >> 48) as u32 % BPS_DENOMINATOR;
        slot >= bps
    }

    /// Apply artificial latency (async). No-op when latency_ms is zero.
    pub async fn apply_latency(&self) {
        let ms = self.latency_ms();
        if ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_blocks_delivery() {
        let shim = ChaosShim::new();
        assert!(shim.should_deliver(0));
        shim.partition(true);
        assert!(!shim.should_deliver(0));
        shim.partition(false);
        assert!(shim.should_deliver(0));
    }

    #[test]
    fn zero_drop_rate_always_delivers() {
        let shim = ChaosShim::new();
        shim.set_drop_rate_bps(0);
        for i in 0..1000 {
            assert!(shim.should_deliver(i));
        }
    }

    #[test]
    fn full_drop_rate_never_delivers() {
        let shim = ChaosShim::new();
        shim.set_drop_rate_bps(10_000);
        for i in 0..1000 {
            assert!(!shim.should_deliver(i));
        }
    }

    #[test]
    fn five_pct_drop_rate_approximate() {
        let shim = ChaosShim::new();
        shim.set_drop_rate_bps(500); // 5%
        let delivered: u64 = (0u64..10_000).filter(|&i| shim.should_deliver(i)).count() as u64;
        // Expect ~95% delivery ± 2%
        assert!(
            delivered > 9_200,
            "expected >92% delivery, got {}",
            delivered
        );
        assert!(
            delivered < 9_800,
            "expected <98% delivery, got {}",
            delivered
        );
    }

    #[tokio::test]
    async fn apply_latency_zero_is_instant() {
        let shim = ChaosShim::new();
        shim.set_latency_ms(0);
        let start = std::time::Instant::now();
        shim.apply_latency().await;
        assert!(start.elapsed().as_millis() < 50);
    }

    #[tokio::test]
    async fn apply_latency_adds_delay() {
        let shim = ChaosShim::new();
        shim.set_latency_ms(50);
        let start = std::time::Instant::now();
        shim.apply_latency().await;
        assert!(start.elapsed().as_millis() >= 40);
    }
}
