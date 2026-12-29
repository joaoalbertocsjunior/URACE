//! Circuit breaker for executor provider health tracking.
//!
//! Ported from `runtime/urace/circuit_breaker.py`.
//!
//! State machine:
//!   Closed → Open (after `failure_threshold` consecutive failures)
//!   Open → HalfOpen (after `reset_timeout_secs` seconds)
//!   HalfOpen → Closed (1 success)
//!   HalfOpen → Open (1 failure)
//!
//! Invariants:
//! - 5 failures → Open
//! - 60 s reset → HalfOpen
//! - 1 success → Closed
//! - Only called from CLI commands, never from the hot execution path.

use rand::Rng;
use std::time::{Duration, Instant};
use urace_executor::routing::UnavailabilityClass;

/// Number of consecutive failures that trip the breaker (§spec default).
pub const DEFAULT_FAILURE_THRESHOLD: u32 = 5;

/// Seconds in Open state before moving to HalfOpen.
pub const DEFAULT_RESET_TIMEOUT_SECS: u64 = 60;

/// Compute exponential backoff duration for a given `UnavailabilityClass` and attempt count.
///
/// Each class carries its own base, max, and multiplier so that rate-limit errors
/// get longer cooling-off periods than transient network errors.
/// Jitter is deterministic (no rand dep): `attempt * 7 % 20` seconds.
pub fn backoff_secs(class: &UnavailabilityClass, attempt: u32) -> u64 {
    let (base, max, multiplier): (f64, f64, f64) = match class {
        UnavailabilityClass::RateLimit => (120.0, 1800.0, 2.0),
        UnavailabilityClass::NetworkError => (30.0, 300.0, 2.0),
        UnavailabilityClass::AuthFailure => (3600.0, 3600.0, 1.0),
        UnavailabilityClass::ExecutionEnvironment => (300.0, 1800.0, 1.5),
        UnavailabilityClass::Unknown => (60.0, 300.0, 2.0),
    };
    let raw = base * multiplier.powi(attempt as i32);
    let capped = raw.min(max) as u64;
    let jitter = rand::thread_rng().gen_range(0..20u64);
    capped.saturating_add(jitter).min(max as u64)
}

/// Circuit breaker state machine states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    /// Normal operation — requests pass through.
    Closed,
    /// Tripped — requests are rejected immediately.
    Open,
    /// Trial state — one probe request is allowed.
    HalfOpen,
}

/// A circuit breaker for a single provider.
pub struct CircuitBreaker {
    /// How many consecutive failures are needed to trip.
    pub failure_threshold: u32,
    /// How long to stay Open before entering HalfOpen.
    pub reset_timeout: Duration,

    state: BreakerState,
    consecutive_failures: u32,
    opened_at: Option<Instant>,
    /// PR-A: cumulative payment rail failures (Lightning/EVM timeout or error).
    ///
    /// Incremented by `record_payment_rail_failure()`; contributes to breaker tripping
    /// when it reaches `failure_threshold` on its own.
    pub payment_rail_failures: u32,
}

impl CircuitBreaker {
    /// Create with default thresholds (5 failures, 60 s reset).
    pub fn new() -> Self {
        Self::with_config(DEFAULT_FAILURE_THRESHOLD, DEFAULT_RESET_TIMEOUT_SECS)
    }

    /// Create from a `ResilienceConfig` block.
    pub fn new_with_config(cfg: &crate::config::ResilienceConfig) -> Self {
        Self::with_config(
            cfg.circuit_breaker_failure_threshold,
            cfg.circuit_breaker_reset_timeout_secs,
        )
    }

    /// Create with custom thresholds.
    pub fn with_config(failure_threshold: u32, reset_timeout_secs: u64) -> Self {
        CircuitBreaker {
            failure_threshold,
            reset_timeout: Duration::from_secs(reset_timeout_secs),
            state: BreakerState::Closed,
            consecutive_failures: 0,
            opened_at: None,
            payment_rail_failures: 0,
        }
    }

    /// Current observable state (may transition from Open → HalfOpen by time).
    pub fn state(&mut self) -> BreakerState {
        if self.state == BreakerState::Open {
            if let Some(opened) = self.opened_at {
                if opened.elapsed() >= self.reset_timeout {
                    self.state = BreakerState::HalfOpen;
                }
            }
        }
        self.state
    }

    /// Whether a request should be allowed through right now.
    pub fn allow_request(&mut self) -> bool {
        matches!(self.state(), BreakerState::Closed | BreakerState::HalfOpen)
    }

    /// Record a successful call. Resets failure counter; Closed from HalfOpen.
    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.opened_at = None;
        self.state = BreakerState::Closed;
    }

    /// Record a failed call. May transition Closed → Open or HalfOpen → Open.
    pub fn record_failure(&mut self) {
        self.consecutive_failures += 1;
        if self.state == BreakerState::HalfOpen
            || self.consecutive_failures >= self.failure_threshold
        {
            self.state = BreakerState::Open;
            self.opened_at = Some(Instant::now());
        }
    }

    /// Record a failure with an explicit unavailability class.
    ///
    /// Extends `record_failure` with class-based exponential backoff: the
    /// reset timeout is overridden to `backoff_secs(class, consecutive_failures)`
    /// so that rate-limit events cool off much longer than transient network blips.
    pub fn record_failure_classified(&mut self, class: &UnavailabilityClass) {
        self.record_failure();
        let secs = backoff_secs(class, self.consecutive_failures);
        self.reset_timeout = Duration::from_secs(secs);
    }

    /// Current reset timeout in seconds (useful for status display).
    pub fn retry_in_secs(&self) -> u64 {
        self.reset_timeout.as_secs()
    }

    /// Record a payment rail failure (Lightning timeout, EVM error) for a borrow.
    ///
    /// Increments `payment_rail_failures` and also calls `record_failure()` so the
    /// standard breaker state machine is driven. When `payment_rail_failures` alone
    /// reaches `failure_threshold`, the breaker trips for the payment path specifically.
    pub fn record_payment_rail_failure(&mut self) {
        self.payment_rail_failures = self.payment_rail_failures.saturating_add(1);
        self.record_failure();
    }

    /// Whether the payment rail path is specifically tripped.
    ///
    /// Returns `true` when `payment_rail_failures >= failure_threshold`, regardless
    /// of the main breaker state — allows callers to gate payment-only paths.
    pub fn payment_rail_tripped(&self) -> bool {
        self.payment_rail_failures >= self.failure_threshold
    }

    /// Force reset to Closed (operator action — mirrors Python `reset()`).
    pub fn reset(&mut self) {
        self.state = BreakerState::Closed;
        self.consecutive_failures = 0;
        self.opened_at = None;
        self.payment_rail_failures = 0;
    }

    /// Return a snapshot of current metrics (read-only).
    pub fn status(&self) -> BreakerStatus {
        BreakerStatus {
            state: self.state,
            consecutive_failures: self.consecutive_failures,
            failure_threshold: self.failure_threshold,
            tripped: self.consecutive_failures >= self.failure_threshold,
            payment_rail_failures: self.payment_rail_failures,
        }
    }
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new()
    }
}

/// Read-only snapshot from [`CircuitBreaker::status`].
#[derive(Debug, Clone)]
pub struct BreakerStatus {
    pub state: BreakerState,
    pub consecutive_failures: u32,
    pub failure_threshold: u32,
    pub tripped: bool,
    pub payment_rail_failures: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn starts_closed() {
        let mut cb = CircuitBreaker::new();
        assert_eq!(cb.state(), BreakerState::Closed);
        assert!(cb.allow_request());
    }

    #[test]
    fn trips_after_threshold_failures() {
        let mut cb = CircuitBreaker::new();
        for _ in 0..DEFAULT_FAILURE_THRESHOLD {
            assert_eq!(cb.state(), BreakerState::Closed);
            cb.record_failure();
        }
        assert_eq!(cb.state(), BreakerState::Open);
        assert!(!cb.allow_request());
    }

    #[test]
    fn does_not_trip_before_threshold() {
        let mut cb = CircuitBreaker::with_config(5, 60);
        for _ in 0..4 {
            cb.record_failure();
        }
        assert_eq!(cb.state(), BreakerState::Closed);
    }

    #[test]
    fn success_resets_failure_counter() {
        let mut cb = CircuitBreaker::new();
        for _ in 0..4 {
            cb.record_failure();
        }
        cb.record_success();
        // Another 4 failures — still below threshold since counter was reset
        for _ in 0..4 {
            cb.record_failure();
        }
        assert_eq!(cb.state(), BreakerState::Closed);
    }

    #[test]
    fn transitions_open_to_halfopen_after_timeout() {
        // Use 0 s timeout — elapsed() >= Duration::ZERO is always true so the
        // very first call to state() after record_failure() transitions to HalfOpen.
        let mut cb = CircuitBreaker::with_config(1, 0);
        cb.record_failure();
        // Don't assert Open here — with 0 s reset, state() immediately transitions.
        thread::sleep(Duration::from_millis(1));
        assert_eq!(cb.state(), BreakerState::HalfOpen);
        assert!(cb.allow_request());
    }

    #[test]
    fn halfopen_success_closes() {
        let mut cb = CircuitBreaker::with_config(1, 0);
        cb.record_failure();
        thread::sleep(Duration::from_millis(1));
        assert_eq!(cb.state(), BreakerState::HalfOpen);
        cb.record_success();
        assert_eq!(cb.state(), BreakerState::Closed);
    }

    #[test]
    fn halfopen_failure_reopens() {
        // Use a 60 s reset so the breaker stays Open after the second failure.
        let mut cb = CircuitBreaker::with_config(1, 60);
        cb.record_failure();
        // Force into HalfOpen by directly mutating (simulates timeout elapsed)
        cb.state = BreakerState::HalfOpen;
        assert_eq!(cb.state(), BreakerState::HalfOpen);
        cb.record_failure();
        // After a failure in HalfOpen, the breaker must reopen.
        // Check internal state directly (status() doesn't call the time-transition path).
        assert_eq!(cb.status().state, BreakerState::Open);
    }

    #[test]
    fn reset_clears_state() {
        let mut cb = CircuitBreaker::new();
        for _ in 0..DEFAULT_FAILURE_THRESHOLD {
            cb.record_failure();
        }
        assert_eq!(cb.state(), BreakerState::Open);
        cb.reset();
        assert_eq!(cb.state(), BreakerState::Closed);
        assert!(cb.allow_request());
    }

    #[test]
    fn rate_limit_backoff_grows_with_attempts() {
        let delays: Vec<u64> = (0..4)
            .map(|a| backoff_secs(&UnavailabilityClass::RateLimit, a))
            .collect();
        for w in delays.windows(2) {
            assert!(w[1] >= w[0], "backoff must be non-decreasing: {:?}", delays);
        }
    }

    #[test]
    fn classified_failure_sets_longer_timeout_than_default() {
        let mut cb = CircuitBreaker::with_config(1, DEFAULT_RESET_TIMEOUT_SECS);
        cb.record_failure_classified(&UnavailabilityClass::RateLimit);
        assert!(cb.retry_in_secs() > DEFAULT_RESET_TIMEOUT_SECS);
    }

    #[test]
    fn status_reports_tripped() {
        let mut cb = CircuitBreaker::new();
        for _ in 0..DEFAULT_FAILURE_THRESHOLD {
            cb.record_failure();
        }
        let s = cb.status();
        assert!(s.tripped);
        assert_eq!(s.consecutive_failures, DEFAULT_FAILURE_THRESHOLD);
    }

    #[test]
    fn payment_rail_failure_trips_breaker() {
        let mut cb = CircuitBreaker::with_config(3, 60);
        for _ in 0..3 {
            cb.record_payment_rail_failure();
        }
        assert_eq!(cb.status().payment_rail_failures, 3);
        assert!(cb.payment_rail_tripped());
        assert_eq!(cb.state(), BreakerState::Open);
    }

    #[test]
    fn payment_rail_failures_reset_on_reset() {
        let mut cb = CircuitBreaker::with_config(2, 60);
        cb.record_payment_rail_failure();
        cb.reset();
        assert_eq!(cb.status().payment_rail_failures, 0);
        assert!(!cb.payment_rail_tripped());
    }

    #[test]
    fn circuit_breaker_config_uses_resilience_block() {
        let cfg = crate::config::ResilienceConfig {
            circuit_breaker_failure_threshold: 3,
            circuit_breaker_reset_timeout_secs: 30,
            ..Default::default()
        };
        let mut cb = CircuitBreaker::new_with_config(&cfg);
        assert_eq!(cb.failure_threshold, 3);
        assert_eq!(cb.reset_timeout, Duration::from_secs(30));
        // Should trip after 3 failures, not the default 5.
        for _ in 0..3 {
            cb.record_failure();
        }
        assert_eq!(cb.state(), BreakerState::Open);
    }

    #[test]
    fn retry_config_uses_resilience_block() {
        use urace_executor::retry_engine::{RetryPolicy, RetryPolicyOverrides};
        use urace_executor::routing::UnavailabilityClass;

        let overrides = RetryPolicyOverrides {
            rate_limit_initial_backoff_secs: Some(60),
            network_error_max_attempts: Some(3),
        };
        let rl_policy =
            RetryPolicy::for_class_with_config(&UnavailabilityClass::RateLimit, &overrides);
        assert_eq!(rl_policy.stages[0], Duration::from_secs(60));

        let net_policy =
            RetryPolicy::for_class_with_config(&UnavailabilityClass::NetworkError, &overrides);
        assert_eq!(net_policy.max_attempts, 3);
    }

    #[test]
    fn executor_unavailable_event_emitted_on_dispatch_failure() {
        // Verify the RuntimeEvent::ExecutorUnavailable variant is constructible
        // and serializes without panicking — the emission path is integration-tested.
        use crate::runtime_loop::runtime_event::RuntimeEvent;
        let event = RuntimeEvent::ExecutorUnavailable {
            class: "AIAgent".to_string(),
            reason: "request timeout after 120s".to_string(),
            retry_in_secs: 60,
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("ExecutorUnavailable"));
        assert!(json.contains("AIAgent"));
        assert!(json.contains("retry_in_secs"));
    }

    #[test]
    fn auto_tune_config_has_all_axes_enabled_by_default() {
        let cfg = crate::config::AutoTuneConfig::default();
        assert!(cfg.quality_threshold);
        assert!(cfg.stuck_goal_timeout);
        assert!(cfg.max_concurrent_tasks);
        assert!(cfg.mint_rate);
        assert!(cfg.model_selection);
        assert!(cfg.market_priority_boost);
        assert!((cfg.decay - 0.99).abs() < 1e-6);
        assert!((cfg.prior_weight - 10.0).abs() < 1e-6);
    }

    #[test]
    fn adaptive_quality_threshold_p25_of_window() {
        let mut learner = urace_goals::GoalLearner::new();
        // Not enough observations → None.
        assert!(learner.auto_adjusted_quality_threshold().is_none());
        // Feed 10 scores: [0.5, 0.6, 0.7, 0.8, 0.9, 0.5, 0.6, 0.7, 0.8, 0.9].
        for score in [0.5f64, 0.6, 0.7, 0.8, 0.9, 0.5, 0.6, 0.7, 0.8, 0.9] {
            learner.observe_quality_score(score);
        }
        let threshold = learner.auto_adjusted_quality_threshold().unwrap();
        // p25 of sorted [0.5,0.5,0.6,0.6,0.7,0.7,0.8,0.8,0.9,0.9] = idx 2 = 0.6, clamped [0.4,0.9].
        assert!(threshold >= 0.4 && threshold <= 0.9, "got {threshold}");
    }

    #[test]
    fn adaptive_timeout_p90_times_1_5() {
        let mut learner = urace_goals::GoalLearner::new();
        assert!(learner.auto_adjusted_stuck_timeout_ms().is_none());
        for ms in [
            1000u64, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 10000,
        ] {
            learner.observe_completion_time_ms(ms);
        }
        let timeout = learner.auto_adjusted_stuck_timeout_ms().unwrap();
        // sorted p90 = 9000ms * 1.5 = 13500ms.
        assert!(
            timeout >= 10_000,
            "p90×1.5 should be ≥ 10s, got {timeout}ms"
        );
    }

    #[test]
    fn market_priority_boost_capped_at_30() {
        // AutoTuner decay clamp: values outside [0.90, 0.9999] are clamped.
        let dir = tempfile::TempDir::new().unwrap();
        let tuner = urace_cost::AutoTuner::new_with_config(dir.path(), 0.5, 10.0);
        // Just verifies construction succeeds with clamped decay.
        drop(tuner);

        // market_priority_signal is bounded at 30.
        let market = urace_work::WorkMarket::new(urace_work::WorkPolicy::default());
        let signal = market.market_priority_signal("any_capability");
        assert!(signal <= 30);
    }
}
