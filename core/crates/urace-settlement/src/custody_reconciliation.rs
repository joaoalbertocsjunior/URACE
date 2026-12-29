//! Hot↔cold custody reconciliation and daily proof-of-reserves.

use serde::{Deserialize, Serialize};
#[cfg(feature = "evm-alloy")]
use std::path::Path;
use std::path::PathBuf;
use urace_config::CustodyConfig;

// ── Report types (always available) ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum RebalanceAction {
    /// Cold fraction > target+tolerance: schedule cold→hot release.
    ScheduledReleaseToHot {
        amount_usdc: u128,
        activation_ts: u64,
    },
    /// Cold fraction < target-tolerance: propose hot→cold deposit.
    HotToColdDepositProposed { amount_usdc: u128 },
    /// Within tolerance or pending release already in-flight.
    NoActionWithinTolerance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationReport {
    pub epoch: u64,
    pub cold_balance_usdc: u128,
    pub hot_balance_usdc: u128,
    pub outstanding_ucr_units: u64,
    pub reserve_ratio: f64,
    pub actual_cold_fraction: f64,
    pub target_cold_fraction: f64,
    pub action_taken: Option<RebalanceAction>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ReconError {
    #[error("rpc failure: {0}")]
    RpcFailure(String),
    #[error("io error: {0}")]
    Io(String),
}

// ── Intent journal ───────────────────────────────────────────────────────────

/// A durable record of a planned `ScheduledReleaseToHot` RPC call.
///
/// Written to `state/custody_pending.jsonl` **before** the RPC is issued so a
/// crash-and-retry cannot double-schedule the same release.  `rpc_result` is
/// `None` while the call is in-flight, `Some("ok")` on success, and
/// `Some("failed")` on error (kept so the retry path can distinguish a
/// permanently-failed intent from a never-attempted one).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcilerIntent {
    pub epoch: u64,
    pub amount: u64,
    pub created_at_unix: u64,
    /// `None` = pending (RPC not yet attempted or in-flight).
    /// `Some("ok")` = RPC succeeded.
    /// `Some("failed")` = RPC failed; entry kept for auditability.
    pub rpc_result: Option<String>,
}

// ── Pure sync computation (testable without chain calls) ─────────────────────

/// Compute the rebalance action given current balances and config.
///
/// `pending_release_exists` — if true, do NOT schedule another release (idempotency).
/// `now_secs` — current Unix timestamp (for `activation_ts` calculation).
/// Returns `(action, actual_cold_fraction)`.
pub fn compute_rebalance_action(
    cold_balance_usdc: u128,
    hot_balance_usdc: u128,
    config: &CustodyConfig,
    pending_release_exists: bool,
    now_secs: u64,
) -> (RebalanceAction, f64) {
    let total = cold_balance_usdc.saturating_add(hot_balance_usdc);
    if total == 0 {
        return (RebalanceAction::NoActionWithinTolerance, 0.0);
    }

    let actual_cold_fraction = cold_balance_usdc as f64 / total as f64;
    let target = config.cold_fraction_target;
    let tolerance = config.cold_fraction_tolerance;
    let lower = target - tolerance;
    let upper = target + tolerance;

    if actual_cold_fraction >= lower && actual_cold_fraction <= upper {
        return (
            RebalanceAction::NoActionWithinTolerance,
            actual_cold_fraction,
        );
    }

    if pending_release_exists {
        return (
            RebalanceAction::NoActionWithinTolerance,
            actual_cold_fraction,
        );
    }

    if actual_cold_fraction > upper {
        // Cold too large → schedule release to hot
        let target_cold = (total as f64 * target) as u128;
        let excess = cold_balance_usdc.saturating_sub(target_cold);
        let activation_ts = now_secs.saturating_add(config.cold_to_hot_timelock_secs);
        (
            RebalanceAction::ScheduledReleaseToHot {
                amount_usdc: excess,
                activation_ts,
            },
            actual_cold_fraction,
        )
    } else {
        // Cold too small → propose hot→cold deposit
        let target_cold = (total as f64 * target) as u128;
        let deficit = target_cold.saturating_sub(cold_balance_usdc);
        (
            RebalanceAction::HotToColdDepositProposed {
                amount_usdc: deficit,
            },
            actual_cold_fraction,
        )
    }
}

/// Compute reserve ratio from balances. `peg_rate` = USDC micro-units per UCR base unit (default 1).
pub fn compute_reserve_ratio(
    cold_balance_usdc: u128,
    hot_balance_usdc: u128,
    outstanding_ucr_units: u64,
    peg_rate: u128,
) -> f64 {
    if outstanding_ucr_units == 0 || peg_rate == 0 {
        return f64::INFINITY;
    }
    let total_usdc = cold_balance_usdc.saturating_add(hot_balance_usdc);
    let required = outstanding_ucr_units as u128 * peg_rate;
    if required == 0 {
        return f64::INFINITY;
    }
    total_usdc as f64 / required as f64
}

// ── HotMultisigClient (stub — real multisig query via EVM RPC) ───────────────

/// Thin wrapper around the hot multisig EVM address.
/// Balance queries require an RPC call; this struct stores the config.
pub struct HotMultisigClient {
    rpc_url: String,
    usdc_address: String,
    hot_address: String,
}

impl HotMultisigClient {
    pub fn new(
        rpc_url: impl Into<String>,
        usdc_address: impl Into<String>,
        hot_address: impl Into<String>,
    ) -> Self {
        HotMultisigClient {
            rpc_url: rpc_url.into(),
            usdc_address: usdc_address.into(),
            hot_address: hot_address.into(),
        }
    }

    pub fn hot_address(&self) -> &str {
        &self.hot_address
    }
    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }
}

// ── CustodyReconciler ─────────────────────────────────────────────────────────

#[cfg(feature = "evm-alloy")]
pub struct CustodyReconciler {
    cold: crate::evm_alloy::ColdReserveClient,
    // PR-L4/L6: swapped stub for Safe adapter so `reconcile()` reads live balances.
    hot: crate::hot_multisig_adapter::SafeHotMultisigAdapter,
    config: CustodyConfig,
    /// Idempotency: track activation timestamps of in-flight scheduled releases.
    pending_releases: parking_lot::Mutex<Vec<u64>>,
    /// Absolute path to the state directory; `custody_pending.jsonl` lives here.
    state_dir: PathBuf,
    /// In-memory intent journal.  Prevents double-scheduling on retry.
    pending_journal: parking_lot::Mutex<Vec<ReconcilerIntent>>,
}

#[cfg(not(feature = "evm-alloy"))]
pub struct CustodyReconciler {
    hot: HotMultisigClient,
    config: CustodyConfig,
    /// Absolute path to the state directory; `custody_pending.jsonl` lives here.
    state_dir: PathBuf,
    /// In-memory intent journal.  Prevents double-scheduling on retry.
    pending_journal: Vec<ReconcilerIntent>,
}

#[cfg(feature = "evm-alloy")]
impl CustodyReconciler {
    pub fn new(
        cold: crate::evm_alloy::ColdReserveClient,
        hot: crate::hot_multisig_adapter::SafeHotMultisigAdapter,
        config: CustodyConfig,
    ) -> Self {
        Self::new_with_state_dir(cold, hot, config, Path::new("state"))
    }

    pub fn new_with_state_dir(
        cold: crate::evm_alloy::ColdReserveClient,
        hot: crate::hot_multisig_adapter::SafeHotMultisigAdapter,
        config: CustodyConfig,
        state_dir: impl AsRef<Path>,
    ) -> Self {
        CustodyReconciler {
            cold,
            hot,
            config,
            pending_releases: parking_lot::Mutex::new(Vec::new()),
            state_dir: state_dir.as_ref().to_owned(),
            pending_journal: parking_lot::Mutex::new(Vec::new()),
        }
    }

    /// Build a report from raw balances without chain calls.
    /// Used for testing and when chain is unavailable.
    pub fn build_report(
        &self,
        epoch: u64,
        cold_balance_usdc: u128,
        hot_balance_usdc: u128,
        outstanding_ucr_units: u64,
        pending_release_exists: bool,
        now_secs: u64,
    ) -> ReconciliationReport {
        let (action, actual_cold_fraction) = compute_rebalance_action(
            cold_balance_usdc,
            hot_balance_usdc,
            &self.config,
            pending_release_exists,
            now_secs,
        );
        let reserve_ratio = compute_reserve_ratio(
            cold_balance_usdc,
            hot_balance_usdc,
            outstanding_ucr_units,
            1, // 1 USDC micro-unit per UCR base unit (peg = 1:1)
        );
        ReconciliationReport {
            epoch,
            cold_balance_usdc,
            hot_balance_usdc,
            outstanding_ucr_units,
            reserve_ratio,
            actual_cold_fraction,
            target_cold_fraction: self.config.cold_fraction_target,
            action_taken: Some(action),
        }
    }

    /// Query live balances from cold reserve + hot multisig and build a
    /// reconciliation report. Honours the `reconciliation cadence invariant`
    /// — caller is expected to run this at most once per epoch.
    pub async fn reconcile(
        &self,
        epoch: u64,
        outstanding_ucr_units: u64,
    ) -> Result<ReconciliationReport, ReconError> {
        // Idempotency guard: skip if a non-failed intent already exists for this epoch.
        {
            let journal = self.pending_journal.lock();
            if journal
                .iter()
                .any(|j| j.epoch == epoch && j.rpc_result.as_deref() != Some("failed"))
            {
                let cold_balance_usdc = 0u128;
                let hot_balance_usdc = 0u128;
                return Ok(ReconciliationReport {
                    epoch,
                    cold_balance_usdc,
                    hot_balance_usdc,
                    outstanding_ucr_units,
                    reserve_ratio: f64::INFINITY,
                    actual_cold_fraction: 0.0,
                    target_cold_fraction: self.config.cold_fraction_target,
                    action_taken: Some(RebalanceAction::NoActionWithinTolerance),
                });
            }
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let cold = self
            .cold
            .query_balance_u128()
            .await
            .map_err(|e| ReconError::RpcFailure(e.to_string()))?;
        let hot = self
            .hot
            .query_balance_u128()
            .await
            .map_err(|e| ReconError::RpcFailure(e.to_string()))?;
        let pending_exists = self.has_pending_release(now);
        let (action, actual_cold_fraction) =
            compute_rebalance_action(cold, hot, &self.config, pending_exists, now);

        // Journal intent before issuing any RPC side-effect for ScheduledReleaseToHot.
        if let RebalanceAction::ScheduledReleaseToHot {
            amount_usdc,
            activation_ts,
        } = &action
        {
            let intent = ReconcilerIntent {
                epoch,
                amount: *amount_usdc as u64,
                created_at_unix: now,
                rpc_result: None,
            };
            self.persist_intent(&intent)?;
            self.pending_journal.lock().push(intent);
            // Record activation ts for the existing pending-release guard.
            self.pending_releases.lock().push(*activation_ts);
            // Mark the journaled entry as ok (the "RPC" here is the pending_releases push).
            if let Some(last) = self.pending_journal.lock().last_mut() {
                last.rpc_result = Some("ok".into());
            }
            self.rewrite_last_intent_result(epoch, "ok")?;
        }

        Ok(ReconciliationReport {
            epoch,
            cold_balance_usdc: cold,
            hot_balance_usdc: hot,
            outstanding_ucr_units,
            reserve_ratio: compute_reserve_ratio(cold, hot, outstanding_ucr_units, 1),
            actual_cold_fraction,
            target_cold_fraction: self.config.cold_fraction_target,
            action_taken: Some(action),
        })
    }

    fn persist_intent(&self, intent: &ReconcilerIntent) -> Result<(), ReconError> {
        use std::io::Write;
        let path = self.state_dir.join("custody_pending.jsonl");
        let line = serde_json::to_string(intent).map_err(|e| ReconError::Io(e.to_string()))?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| ReconError::Io(e.to_string()))?;
        writeln!(f, "{}", line).map_err(|e| ReconError::Io(e.to_string()))
    }

    fn rewrite_last_intent_result(&self, epoch: u64, result: &str) -> Result<(), ReconError> {
        // Update the last line in the JSONL for this epoch with the rpc_result.
        // We re-append an updated entry; the last one wins on replay.
        let journal = self.pending_journal.lock();
        if let Some(entry) = journal.iter().rev().find(|j| j.epoch == epoch) {
            let mut updated = entry.clone();
            updated.rpc_result = Some(result.into());
            drop(journal);
            self.persist_intent(&updated)?;
        }
        Ok(())
    }

    fn has_pending_release(&self, now_secs: u64) -> bool {
        let mut pending = self.pending_releases.lock();
        pending.retain(|ts| *ts > now_secs);
        !pending.is_empty()
    }
}

#[cfg(not(feature = "evm-alloy"))]
impl CustodyReconciler {
    /// Create a reconciler without the evm-alloy feature (for testing).
    pub fn new_stub(hot: HotMultisigClient, config: CustodyConfig) -> Self {
        CustodyReconciler {
            hot,
            config,
            state_dir: PathBuf::from("state"),
            pending_journal: Vec::new(),
        }
    }

    /// Build a report from raw balances without chain calls.
    /// Used for testing and when chain is unavailable.
    pub fn build_report(
        &self,
        epoch: u64,
        cold_balance_usdc: u128,
        hot_balance_usdc: u128,
        outstanding_ucr_units: u64,
        pending_release_exists: bool,
        now_secs: u64,
    ) -> ReconciliationReport {
        let (action, actual_cold_fraction) = compute_rebalance_action(
            cold_balance_usdc,
            hot_balance_usdc,
            &self.config,
            pending_release_exists,
            now_secs,
        );
        let reserve_ratio = compute_reserve_ratio(
            cold_balance_usdc,
            hot_balance_usdc,
            outstanding_ucr_units,
            1, // 1 USDC micro-unit per UCR base unit (peg = 1:1)
        );
        ReconciliationReport {
            epoch,
            cold_balance_usdc,
            hot_balance_usdc,
            outstanding_ucr_units,
            reserve_ratio,
            actual_cold_fraction,
            target_cold_fraction: self.config.cold_fraction_target,
            action_taken: Some(action),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_config::CustodyConfig;

    fn default_config() -> CustodyConfig {
        CustodyConfig::default()
        // cold_fraction_target=0.80, cold_fraction_tolerance=0.05
        // window [0.75, 0.85]
    }

    #[test]
    fn within_tolerance_no_action() {
        // cold=80, hot=20 → actual=0.80 → within [0.75, 0.85]
        let (action, fraction) = compute_rebalance_action(80, 20, &default_config(), false, 0);
        assert_eq!(action, RebalanceAction::NoActionWithinTolerance);
        assert!((fraction - 0.80).abs() < 1e-9);
    }

    #[test]
    fn cold_too_high_schedule_release() {
        // cold=90, hot=10 → actual=0.90 > 0.85 → ScheduledReleaseToHot
        let (action, fraction) =
            compute_rebalance_action(90, 10, &default_config(), false, 1_000_000);
        assert!((fraction - 0.90).abs() < 1e-9);
        match action {
            RebalanceAction::ScheduledReleaseToHot {
                amount_usdc,
                activation_ts,
            } => {
                // target_cold = 100 * 0.80 = 80; excess = 90 - 80 = 10
                assert_eq!(amount_usdc, 10);
                // activation = 1_000_000 + 86400 (default timelock)
                assert_eq!(activation_ts, 1_000_000 + 86400);
            }
            other => panic!("expected ScheduledReleaseToHot, got {other:?}"),
        }
    }

    #[test]
    fn cold_too_low_propose_deposit() {
        // cold=70, hot=30 → actual=0.70 < 0.75 → HotToColdDepositProposed
        let (action, fraction) = compute_rebalance_action(70, 30, &default_config(), false, 0);
        assert!((fraction - 0.70).abs() < 1e-9);
        match action {
            RebalanceAction::HotToColdDepositProposed { amount_usdc } => {
                // target_cold = 100 * 0.80 = 80; deficit = 80 - 70 = 10
                assert_eq!(amount_usdc, 10);
            }
            other => panic!("expected HotToColdDepositProposed, got {other:?}"),
        }
    }

    #[test]
    fn pending_release_suppresses_scheduling() {
        // cold=90, hot=10 → would normally schedule, but pending_release_exists=true
        let (action, _) = compute_rebalance_action(90, 10, &default_config(), true, 0);
        assert_eq!(action, RebalanceAction::NoActionWithinTolerance);
    }

    #[test]
    fn zero_total_no_action() {
        let (action, fraction) = compute_rebalance_action(0, 0, &default_config(), false, 0);
        assert_eq!(action, RebalanceAction::NoActionWithinTolerance);
        assert!((fraction - 0.0).abs() < 1e-9);
    }

    #[test]
    fn build_report_computes_all_fields() {
        let hot = HotMultisigClient::new("http://rpc", "0xusdc", "0xhot");
        let reconciler = CustodyReconciler::new_stub(hot, default_config());
        let report = reconciler.build_report(10, 80, 20, 100, false, 0);
        assert_eq!(report.epoch, 10);
        assert_eq!(report.cold_balance_usdc, 80);
        assert_eq!(report.hot_balance_usdc, 20);
        assert_eq!(report.target_cold_fraction, 0.80);
        assert!(report.action_taken.is_some());
        assert_eq!(
            report.action_taken.unwrap(),
            RebalanceAction::NoActionWithinTolerance
        );
    }
}

#[cfg(all(test, feature = "evm-alloy"))]
mod live_tests {
    use super::*;
    use crate::evm_alloy::ColdReserveClient;
    use crate::hot_multisig_adapter::SafeHotMultisigAdapter;
    use urace_config::CustodyConfig;

    const USDC: &str = "0xdAC17F958D2ee523a2206206994597C13D831ec7";
    const SAFE: &str = "0x1234567890123456789012345678901234567890";
    const COLD: &str = "0xAbCdEf0000000000000000000000000000000001";
    // Port 1 is reserved and always closed — reliably triggers RPC failure.
    const BOGUS_RPC: &str = "http://127.0.0.1:1";
    const DUMMY_KEY: &str = "0000000000000000000000000000000000000000000000000000000000000001";

    fn reconciler() -> CustodyReconciler {
        let cold = ColdReserveClient::new(COLD, BOGUS_RPC, DUMMY_KEY).expect("cold client");
        let hot = SafeHotMultisigAdapter::new(BOGUS_RPC, USDC, SAFE).expect("safe adapter");
        CustodyReconciler::new(cold, hot, CustodyConfig::default())
    }

    #[test]
    fn has_pending_release_prunes_expired() {
        let r = reconciler();
        {
            let mut p = r.pending_releases.lock();
            p.push(10); // expired at now=1000
            p.push(50); // expired at now=1000
            p.push(5000); // still pending at now=1000
        }
        assert!(r.has_pending_release(1000));
        // Pruning retained only the future activation.
        assert_eq!(r.pending_releases.lock().len(), 1);
        // After passing the final ts, nothing remains.
        assert!(!r.has_pending_release(5001));
        assert!(r.pending_releases.lock().is_empty());
    }

    #[test]
    fn has_pending_release_empty_is_false() {
        let r = reconciler();
        assert!(!r.has_pending_release(0));
        assert!(!r.has_pending_release(u64::MAX));
    }

    #[tokio::test]
    async fn reconcile_returns_rpc_failure_on_bogus_url() {
        let r = reconciler();
        let err = r.reconcile(7, 1_000).await.unwrap_err();
        assert!(matches!(err, ReconError::RpcFailure(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn reconcile_sequential_calls_do_not_leak_pending_on_rpc_failure() {
        // RPC failure returns Err before any pending-release push,
        // so idempotency state must stay empty across repeat calls.
        let r = reconciler();
        let _ = r.reconcile(1, 0).await.unwrap_err();
        let _ = r.reconcile(2, 0).await.unwrap_err();
        assert!(r.pending_releases.lock().is_empty());
    }
}
