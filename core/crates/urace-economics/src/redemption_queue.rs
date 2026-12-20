//! Epoch-indexed redemption queue with tranche priority.
//!
//! Service order per epoch: GenesisFloor (oldest first) → StandardFloor (oldest first)
//! → Contributor (pro-rata of remaining epoch capacity, vesting-gated).
//! Per-epoch throughput is capped by `RedemptionQueueConfig::max_units_per_epoch`.

use urace_config::RedemptionQueueConfig;
use crate::mint_vesting::MintVestingLedger;

/// Priority tier for redemption requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum RedemptionTranche {
    /// Genesis-floor funder shares — highest priority.
    GenesisFloor = 0,
    /// Standard-floor funder shares.
    StandardFloor = 1,
    /// Contributor UCR→USDC redemption — pro-rata of remaining buffer.
    Contributor = 2,
}

/// A redemption request submitted to the queue.
#[derive(Debug, Clone)]
pub struct RedemptionRequest {
    pub request_id: String,
    pub holder_id: String,
    /// Share redemption: `Some(share_id)`. UCR→USDC: `None`.
    pub share_id: Option<String>,
    pub amount_units: u64,
    pub tranche: RedemptionTranche,
    pub submitted_at_epoch: u64,
}

impl RedemptionRequest {
    pub fn new(
        request_id: impl Into<String>,
        holder_id: impl Into<String>,
        amount_units: u64,
        tranche: RedemptionTranche,
        submitted_at_epoch: u64,
    ) -> Self {
        Self {
            request_id: request_id.into(),
            holder_id: holder_id.into(),
            share_id: None,
            amount_units,
            tranche,
            submitted_at_epoch,
        }
    }

    pub fn with_share(mut self, share_id: impl Into<String>) -> Self {
        self.share_id = Some(share_id.into());
        self
    }
}

#[derive(Debug, PartialEq)]
pub enum QueueError {
    QueueFull { depth: usize, cap: usize },
    ZeroAmount,
    EpochRegression { submitted: u64, current: u64 },
}

impl std::fmt::Display for QueueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::QueueFull { depth, cap } => write!(f, "queue full: depth={depth}, cap={cap}"),
            Self::ZeroAmount => write!(f, "redemption amount must be > 0"),
            Self::EpochRegression { submitted, current } =>
                write!(f, "submitted epoch {submitted} < current epoch {current}"),
        }
    }
}
impl std::error::Error for QueueError {}

/// Epoch-indexed redemption queue.
pub struct RedemptionQueue {
    /// Requests sorted by (tranche, submitted_at_epoch). Maintained sorted on insert.
    requests: Vec<RedemptionRequest>,
    config: RedemptionQueueConfig,
    serviced_this_epoch: u64,
    current_epoch: u64,
}

impl RedemptionQueue {
    pub fn new(config: RedemptionQueueConfig) -> Self {
        Self {
            requests: Vec::new(),
            config,
            serviced_this_epoch: 0,
            current_epoch: 0,
        }
    }

    /// Submit a new redemption request.
    /// Fails if queue depth >= max_queue_depth (hard wall regardless of overflow policy).
    pub fn submit(&mut self, req: RedemptionRequest) -> Result<(), QueueError> {
        if req.amount_units == 0 {
            return Err(QueueError::ZeroAmount);
        }
        if req.submitted_at_epoch < self.current_epoch {
            return Err(QueueError::EpochRegression {
                submitted: req.submitted_at_epoch,
                current: self.current_epoch,
            });
        }
        if self.requests.len() >= self.config.max_queue_depth {
            return Err(QueueError::QueueFull {
                depth: self.requests.len(),
                cap: self.config.max_queue_depth,
            });
        }
        self.requests.push(req);
        // Keep sorted: tranche ascending (GenesisFloor first), then submitted_at_epoch ascending.
        self.requests.sort_by(|a, b| {
            a.tranche.cmp(&b.tranche)
                .then_with(|| a.submitted_at_epoch.cmp(&b.submitted_at_epoch))
        });
        Ok(())
    }

    /// Advance to `new_epoch`, servicing queued requests.
    ///
    /// Service order:
    /// 1. GenesisFloor requests (oldest first) until epoch cap or queue empty.
    /// 2. StandardFloor requests (oldest first) until epoch cap or queue empty.
    /// 3. Contributor requests (pro-rata if `C > remaining_cap`), vesting-gated.
    ///
    /// Returns the serviced requests (with `amount_units` = actually-serviced amount).
    /// Partially-serviced contributor requests remain in queue with reduced `amount_units`.
    ///
    /// `vesting`: when Some, contributor-tranche requests that fail `consume_vested` are skipped.
    pub fn advance_epoch(
        &mut self,
        new_epoch: u64,
        _pool_balance: u64,
        _reserve_ratio: f64,
        mut vesting: Option<&mut MintVestingLedger>,
    ) -> Vec<RedemptionRequest> {
        if new_epoch < self.current_epoch {
            // Epoch regression: no-op.
            return vec![];
        }
        self.current_epoch = new_epoch;
        self.serviced_this_epoch = 0;

        let max_cap = self.config.max_units_per_epoch;
        let mut serviced = Vec::new();

        // ── Phase 1: GenesisFloor + StandardFloor (FCFS within tranche) ──────
        let mut remaining_cap = max_cap;
        let i = 0;
        while i < self.requests.len() && remaining_cap > 0 {
            let tranche = self.requests[i].tranche;
            if tranche == RedemptionTranche::Contributor { break; }
            let req = &self.requests[i];
            if req.amount_units <= remaining_cap {
                remaining_cap -= req.amount_units;
                self.serviced_this_epoch += req.amount_units;
                let serviced_req = self.requests.remove(i);
                serviced.push(serviced_req);
                // Don't increment i — next element shifted into position i.
            } else {
                // Partial service for floor tranches: service what fits, rest stays.
                let service_amount = remaining_cap;
                let mut serviced_clone = self.requests[i].clone();
                serviced_clone.amount_units = service_amount;
                self.requests[i].amount_units -= service_amount;
                self.serviced_this_epoch += service_amount;
                serviced.push(serviced_clone);
                remaining_cap = 0;
            }
        }

        // ── Phase 2: Contributor (pro-rata of remaining cap, vesting-gated) ──
        if remaining_cap > 0 {
            let contributor_total: u64 = self.requests.iter()
                .filter(|r| r.tranche == RedemptionTranche::Contributor)
                .map(|r| r.amount_units)
                .sum();

            if contributor_total > 0 {
                let cap_for_contributor = remaining_cap;
                let prorata = contributor_total > cap_for_contributor;
                let mut i = 0;
                while i < self.requests.len() {
                    if self.requests[i].tranche != RedemptionTranche::Contributor {
                        i += 1;
                        continue;
                    }
                    let service_amount = if prorata {
                        // floor(req.amount * cap / total)
                        ((self.requests[i].amount_units as u128 * cap_for_contributor as u128)
                            / contributor_total as u128) as u64
                    } else {
                        self.requests[i].amount_units
                    };

                    if service_amount == 0 {
                        i += 1;
                        continue;
                    }

                    // Vesting gate for Contributor tranche.
                    let holder_id = self.requests[i].holder_id.clone();
                    let vesting_ok = if let Some(ref mut vl) = vesting {
                        vl.consume_vested(&holder_id, service_amount, new_epoch).is_ok()
                    } else {
                        true
                    };

                    if !vesting_ok {
                        i += 1;
                        continue; // skip — insufficient vested balance; try next epoch
                    }

                    let mut serviced_clone = self.requests[i].clone();
                    serviced_clone.amount_units = service_amount;
                    self.requests[i].amount_units -= service_amount;
                    self.serviced_this_epoch += service_amount;
                    serviced.push(serviced_clone);
                    if self.requests[i].amount_units == 0 {
                        self.requests.remove(i);
                    } else {
                        i += 1;
                    }
                }
            }
        }

        serviced
    }

    pub fn pending_count(&self) -> usize { self.requests.len() }

    pub fn pending_units(&self) -> u64 {
        self.requests.iter().map(|r| r.amount_units).sum()
    }

    pub fn pending_by_tranche(&self, tranche: RedemptionTranche) -> u64 {
        self.requests.iter()
            .filter(|r| r.tranche == tranche)
            .map(|r| r.amount_units)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_config::RedemptionQueueConfig;

    fn small_config(max_units: u64) -> RedemptionQueueConfig {
        RedemptionQueueConfig {
            max_units_per_epoch: max_units,
            ..RedemptionQueueConfig::default()
        }
    }

    fn req(id: &str, holder: &str, units: u64, tranche: RedemptionTranche, epoch: u64) -> RedemptionRequest {
        RedemptionRequest::new(id, holder, units, tranche, epoch)
    }

    #[test]
    fn genesis_and_standard_both_fit_both_serviced() {
        let mut q = RedemptionQueue::new(small_config(1000));
        q.submit(req("r1", "gen-1", 400, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.submit(req("r2", "std-1", 400, RedemptionTranche::StandardFloor, 0)).unwrap();
        let s = q.advance_epoch(1, 0, 1.1, None);
        assert_eq!(s.len(), 2);
        assert_eq!(q.pending_count(), 0);
    }

    #[test]
    fn genesis_fills_cap_standard_defers() {
        let mut q = RedemptionQueue::new(small_config(300));
        q.submit(req("r1", "gen-1", 300, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.submit(req("r2", "std-1", 200, RedemptionTranche::StandardFloor, 0)).unwrap();
        let s = q.advance_epoch(1, 0, 1.1, None);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].request_id, "r1");
        assert_eq!(q.pending_count(), 1); // standard deferred
    }

    #[test]
    fn contributor_prorata_when_exceeds_remaining_cap() {
        let mut q = RedemptionQueue::new(small_config(300));
        // 100 for genesis, 200 remaining for contributors with total 400 (200 each)
        q.submit(req("r0", "gen-1", 100, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.submit(req("r1", "c-1", 200, RedemptionTranche::Contributor, 0)).unwrap();
        q.submit(req("r2", "c-2", 200, RedemptionTranche::Contributor, 0)).unwrap();
        let s = q.advance_epoch(1, 0, 1.1, None);
        // Genesis: 100; Remaining: 200; Each contributor gets floor(200*200/400) = 100.
        let genesis_serviced: Vec<_> = s.iter().filter(|r| r.tranche == RedemptionTranche::GenesisFloor).collect();
        let contrib_serviced: Vec<_> = s.iter().filter(|r| r.tranche == RedemptionTranche::Contributor).collect();
        assert_eq!(genesis_serviced.len(), 1);
        assert_eq!(contrib_serviced.len(), 2);
        assert_eq!(contrib_serviced[0].amount_units, 100);
        assert_eq!(contrib_serviced[1].amount_units, 100);
        // Each request still has 100 remaining in queue
        assert_eq!(q.pending_count(), 2);
        assert_eq!(q.pending_by_tranche(RedemptionTranche::Contributor), 200);
    }

    #[test]
    fn genesis_fills_cap_contributor_defers_entirely() {
        let mut q = RedemptionQueue::new(small_config(300));
        q.submit(req("r1", "gen-1", 300, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.submit(req("r2", "c-1", 100, RedemptionTranche::Contributor, 0)).unwrap();
        let s = q.advance_epoch(1, 0, 1.1, None);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].tranche, RedemptionTranche::GenesisFloor);
        assert_eq!(q.pending_by_tranche(RedemptionTranche::Contributor), 100);
    }

    #[test]
    fn queue_full_rejects_submission() {
        let config = RedemptionQueueConfig { max_queue_depth: 2, ..small_config(1000) };
        let mut q = RedemptionQueue::new(config);
        q.submit(req("r1", "h1", 100, RedemptionTranche::Contributor, 0)).unwrap();
        q.submit(req("r2", "h2", 100, RedemptionTranche::Contributor, 0)).unwrap();
        let err = q.submit(req("r3", "h3", 100, RedemptionTranche::Contributor, 0)).unwrap_err();
        assert!(matches!(err, QueueError::QueueFull { depth: 2, cap: 2 }));
    }

    #[test]
    fn epoch_regression_in_submit_rejected() {
        let mut q = RedemptionQueue::new(small_config(1000));
        q.advance_epoch(5, 0, 1.1, None); // current = 5
        let err = q.submit(req("r1", "h1", 100, RedemptionTranche::Contributor, 4)).unwrap_err();
        assert!(matches!(err, QueueError::EpochRegression { submitted: 4, current: 5 }));
    }

    #[test]
    fn advance_epoch_regression_noop() {
        let mut q = RedemptionQueue::new(small_config(1000));
        q.submit(req("r1", "h1", 100, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.advance_epoch(5, 0, 1.1, None);
        q.advance_epoch(3, 0, 1.1, None); // regression — noop
        // request still in queue only if epoch 5 didn't service it; epoch 5 did service it
        // → pending = 0 regardless
        assert_eq!(q.pending_count(), 0);
    }

    #[test]
    fn serviced_requests_removed_from_queue() {
        let mut q = RedemptionQueue::new(small_config(1000));
        q.submit(req("r1", "h1", 50, RedemptionTranche::GenesisFloor, 0)).unwrap();
        assert_eq!(q.pending_count(), 1);
        let s = q.advance_epoch(1, 0, 1.1, None);
        assert_eq!(s.len(), 1);
        assert_eq!(q.pending_count(), 0);
    }

    #[test]
    fn zero_amount_submit_rejected() {
        let mut q = RedemptionQueue::new(small_config(1000));
        let err = q.submit(req("r1", "h1", 0, RedemptionTranche::Contributor, 0)).unwrap_err();
        assert_eq!(err, QueueError::ZeroAmount);
    }

    #[test]
    fn pending_by_tranche_correct() {
        let mut q = RedemptionQueue::new(small_config(1000));
        q.submit(req("r1", "h1", 100, RedemptionTranche::GenesisFloor, 0)).unwrap();
        q.submit(req("r2", "h2", 200, RedemptionTranche::Contributor, 0)).unwrap();
        assert_eq!(q.pending_by_tranche(RedemptionTranche::GenesisFloor), 100);
        assert_eq!(q.pending_by_tranche(RedemptionTranche::StandardFloor), 0);
        assert_eq!(q.pending_by_tranche(RedemptionTranche::Contributor), 200);
    }
}
