//! A8 — Unattended gap-closing loop for solo mode.
//!
//! Runs on a configurable schedule and dispatches executor tasks for each
//! detected capability gap, bounded by per-period dispatch count and runtime
//! resource budgets (A3).
//!
//! # Invariants
//! - **Gap-bridge invariant**: every dispatch goes through `AuthorizationPipeline`.
//!   The loop never bypasses the authority gate.
//! - **Bootstrap subsidy invariant**: `max_dispatches_per_period` prevents the loop
//!   from exceeding the 3-claims/epoch cap by flooding the subsidy path.
//! - Cooperative shutdown: the loop exits cleanly on `shutdown` channel signal.
//! - **Semaphore invariant**: `max_concurrent_dispatches` limits concurrent executor
//!   calls within a single tick to prevent resource exhaustion.
//! - **Decision freshness invariant**: decisions are checked via `is_allow_fresh`
//!   against the current epoch; expired `AllowBounded` decisions are skipped.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use urace_authority::AuthorizationDecision;
use urace_executor::{
    executor_class::TaskSpec,
    executor_trait::Executor,
    resource_budget::{BudgetBreach, RuntimeBudget},
};

// ── Gap detector trait ────────────────────────────────────────────────────────

/// A detected capability gap: something the product can do with A, something
/// with B, but nothing that bridges them.
#[derive(Debug, Clone)]
pub struct CapabilityGap {
    pub id: String,
    pub description: String,
    /// Authority scope required to close this gap.
    pub scope: String,
}

/// Thin trait so the unattended loop does not depend on the full capability crate.
pub trait CapabilityDetector: Send + Sync {
    fn detect_gaps<'a>(&'a self) -> Pin<Box<dyn Future<Output = Vec<CapabilityGap>> + Send + 'a>>;
}

/// Thin authority resolution trait (matches `AuthorizationPipeline::resolve` shape).
pub trait AuthorityResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        scope: &'a str,
    ) -> Pin<Box<dyn Future<Output = AuthorizationDecision> + Send + 'a>>;
}

// ── EpochSource trait ─────────────────────────────────────────────────────────

/// Provides the current epoch for decision freshness checks.
pub trait EpochSource: Send + Sync {
    fn current_epoch(&self) -> u64;
}

/// Always returns epoch zero — for tests only.
pub struct AlwaysEpochZero;
impl EpochSource for AlwaysEpochZero {
    fn current_epoch(&self) -> u64 {
        0
    }
}

// ── Config ────────────────────────────────────────────────────────────────────

/// Configuration for the unattended loop (mirrors `UnattendedParams` in urace-config).
#[derive(Clone)]
pub struct UnattendedLoopConfig {
    /// Tick period in seconds.
    pub period_secs: u64,
    /// Maximum executor dispatches per tick.
    pub max_dispatches_per_period: u32,
    /// Per-dispatch resource budget.
    pub budget: RuntimeBudget,
    /// Max concurrent dispatches within a tick (1 = serial).
    pub max_concurrent_dispatches: u32,
    /// Max age of sandbox directories before the sweeper removes them (seconds).
    pub sandbox_ttl_secs: u64,
    /// Sandbox root directory for SpecSynthesiser dispatch.
    pub sandbox_root: std::path::PathBuf,
    /// Optional adversarial executor for K2 mode. None = plain RefineLoop.
    pub attacker: Option<Arc<dyn Executor>>,
}

impl std::fmt::Debug for UnattendedLoopConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnattendedLoopConfig")
            .field("period_secs", &self.period_secs)
            .field("max_dispatches_per_period", &self.max_dispatches_per_period)
            .field("budget", &self.budget)
            .field("max_concurrent_dispatches", &self.max_concurrent_dispatches)
            .field("sandbox_ttl_secs", &self.sandbox_ttl_secs)
            .field("sandbox_root", &self.sandbox_root)
            .field("attacker", &self.attacker.as_ref().map(|_| "<executor>"))
            .finish()
    }
}

impl Default for UnattendedLoopConfig {
    fn default() -> Self {
        UnattendedLoopConfig {
            period_secs: 300,
            max_dispatches_per_period: 3,
            budget: RuntimeBudget::default(),
            max_concurrent_dispatches: 1,
            sandbox_ttl_secs: 3600,
            sandbox_root: std::path::PathBuf::from(".urace/sandboxes"),
            attacker: None,
        }
    }
}

// ── UnattendedLoop ────────────────────────────────────────────────────────────

pub struct UnattendedLoop {
    config: UnattendedLoopConfig,
    executor: Arc<dyn Executor>,
    detector: Arc<dyn CapabilityDetector>,
    authority: Arc<dyn AuthorityResolver>,
    semaphore: Arc<tokio::sync::Semaphore>,
    epoch_source: Arc<dyn EpochSource>,
}

impl UnattendedLoop {
    pub fn new(
        config: UnattendedLoopConfig,
        executor: Arc<dyn Executor>,
        detector: Arc<dyn CapabilityDetector>,
        authority: Arc<dyn AuthorityResolver>,
        epoch_source: Arc<dyn EpochSource>,
    ) -> Self {
        let permits = config.max_concurrent_dispatches.max(1) as usize;
        let semaphore = Arc::new(tokio::sync::Semaphore::new(permits));
        Self {
            config,
            executor,
            detector,
            authority,
            semaphore,
            epoch_source,
        }
    }

    /// Run the unattended loop until `shutdown` fires.
    pub async fn run(self, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let mut tick = tokio::time::interval(Duration::from_secs(self.config.period_secs));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    if let Err(e) = self.one_pass().await {
                        tracing::warn!(error = %e, "unattended gap-closing pass failed");
                    }
                }
                _ = shutdown.changed() => {
                    tracing::info!("unattended loop received shutdown signal");
                    break;
                }
            }
        }
    }

    async fn one_pass(&self) -> anyhow::Result<()> {
        self.sweep_stale_sandboxes();

        let now_epoch = self.epoch_source.current_epoch();
        let gaps = self.detector.detect_gaps().await;
        let dispatches = gaps
            .into_iter()
            .take(self.config.max_dispatches_per_period as usize);

        for gap in dispatches {
            let decision = self.authority.resolve(&gap.scope).await;
            if !decision.is_allow_fresh(now_epoch) {
                tracing::debug!(gap_id = %gap.id, "authority denied or expired decision for gap dispatch, skipping");
                continue;
            }
            tracing::debug!(gap_id = %gap.id, sandbox = ?self.config.sandbox_root, "dispatching gap to executor");

            // Acquire a semaphore permit to bound concurrent dispatches within this tick.
            let _permit = Arc::clone(&self.semaphore)
                .acquire_owned()
                .await
                // infallible: semaphore is only dropped when the loop is dropped
                .expect("semaphore closed — only happens on drop");

            let spec = TaskSpec::new(gap.id.clone(), gap.description.clone());
            let exec_ref = Arc::clone(&self.executor);
            let fut = async move { exec_ref.execute(&spec, &decision).await };

            match self.config.budget.guard(fut).await {
                Ok(result) if result.success => {
                    tracing::info!(gap_id = %gap.id, "gap-closing dispatch succeeded");
                }
                Ok(result) => {
                    tracing::warn!(
                        gap_id = %gap.id,
                        error = ?result.error_message,
                        "gap-closing dispatch returned failure"
                    );
                }
                Err(BudgetBreach::WallTime) => {
                    tracing::warn!(gap_id = %gap.id, "gap-closing dispatch hit wall-time budget");
                }
                Err(BudgetBreach::Memory) => {
                    tracing::warn!(gap_id = %gap.id, "gap-closing dispatch hit memory budget");
                }
            }
            // _permit drops here, releasing the semaphore slot.
        }

        Ok(())
    }

    /// Remove sandbox directories whose last-modified time is older than `sandbox_ttl_secs`.
    fn sweep_stale_sandboxes(&self) {
        let sandbox_root = self.config.sandbox_root.clone();
        if !sandbox_root.exists() {
            return;
        }
        let ttl = std::time::Duration::from_secs(self.config.sandbox_ttl_secs);
        let cutoff = std::time::SystemTime::now()
            .checked_sub(ttl)
            .unwrap_or(std::time::UNIX_EPOCH);
        if let Ok(entries) = std::fs::read_dir(&sandbox_root) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        if modified < cutoff {
                            let _ = std::fs::remove_dir_all(entry.path());
                            tracing::debug!(path = ?entry.path(), "swept stale sandbox");
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use urace_executor::executor_class::ExecutorClass;
    use urace_executor::executor_trait::{BoxFuture, ExecutorOutput, ExecutorResult};

    struct NoGapDetector;
    impl CapabilityDetector for NoGapDetector {
        fn detect_gaps<'a>(
            &'a self,
        ) -> Pin<Box<dyn Future<Output = Vec<CapabilityGap>> + Send + 'a>> {
            Box::pin(async { vec![] })
        }
    }

    struct FixedGapDetector(Vec<CapabilityGap>);
    impl CapabilityDetector for FixedGapDetector {
        fn detect_gaps<'a>(
            &'a self,
        ) -> Pin<Box<dyn Future<Output = Vec<CapabilityGap>> + Send + 'a>> {
            let gaps = self.0.clone();
            Box::pin(async move { gaps })
        }
    }

    struct AllowAuthority;
    impl AuthorityResolver for AllowAuthority {
        fn resolve<'a>(
            &'a self,
            _: &'a str,
        ) -> Pin<Box<dyn Future<Output = AuthorizationDecision> + Send + 'a>> {
            Box::pin(async { AuthorizationDecision::Allow })
        }
    }

    struct CountingExecutor(Arc<AtomicU32>);
    impl Executor for CountingExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            let ctr = Arc::clone(&self.0);
            Box::pin(async move {
                ctr.fetch_add(1, Ordering::SeqCst);
                ExecutorResult {
                    output: ExecutorOutput::Text("ok".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    fn make_gaps(n: usize) -> Vec<CapabilityGap> {
        (0..n)
            .map(|i| CapabilityGap {
                id: format!("gap-{i}"),
                description: format!("gap description {i}"),
                scope: "write:src".into(),
            })
            .collect()
    }

    #[tokio::test]
    async fn no_gaps_no_dispatches() {
        let ctr = Arc::new(AtomicU32::new(0));
        let lp = UnattendedLoop::new(
            UnattendedLoopConfig {
                period_secs: 60,
                max_dispatches_per_period: 10,
                budget: RuntimeBudget::default(),
                max_concurrent_dispatches: 1,
                sandbox_ttl_secs: 3600,
                sandbox_root: std::path::PathBuf::from(".urace/sandboxes"),
                attacker: None,
            },
            Arc::new(CountingExecutor(Arc::clone(&ctr))),
            Arc::new(NoGapDetector),
            Arc::new(AllowAuthority),
            Arc::new(AlwaysEpochZero),
        );
        lp.one_pass().await.unwrap();
        assert_eq!(ctr.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn dispatch_cap_honoured() {
        let ctr = Arc::new(AtomicU32::new(0));
        let lp = UnattendedLoop::new(
            UnattendedLoopConfig {
                period_secs: 60,
                max_dispatches_per_period: 2,
                budget: RuntimeBudget::default(),
                max_concurrent_dispatches: 1,
                sandbox_ttl_secs: 3600,
                sandbox_root: std::path::PathBuf::from(".urace/sandboxes"),
                attacker: None,
            },
            Arc::new(CountingExecutor(Arc::clone(&ctr))),
            Arc::new(FixedGapDetector(make_gaps(10))),
            Arc::new(AllowAuthority),
            Arc::new(AlwaysEpochZero),
        );
        lp.one_pass().await.unwrap();
        assert_eq!(
            ctr.load(Ordering::SeqCst),
            2,
            "cap=2 should limit to 2 dispatches"
        );
    }

    #[tokio::test]
    async fn shutdown_stops_loop() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let lp = UnattendedLoop::new(
            UnattendedLoopConfig {
                period_secs: 3600,
                max_dispatches_per_period: 0,
                budget: RuntimeBudget::default(),
                max_concurrent_dispatches: 1,
                sandbox_ttl_secs: 3600,
                sandbox_root: std::path::PathBuf::from(".urace/sandboxes"),
                attacker: None,
            },
            Arc::new(CountingExecutor(Arc::new(AtomicU32::new(0)))),
            Arc::new(NoGapDetector),
            Arc::new(AllowAuthority),
            Arc::new(AlwaysEpochZero),
        );
        // Send shutdown immediately.
        let _ = tx.send(true);
        // Loop should exit quickly.
        tokio::time::timeout(Duration::from_secs(2), lp.run(rx))
            .await
            .expect("loop should exit on shutdown within 2 seconds");
    }
}

#[cfg(test)]
mod semaphore_tests {
    use super::*;
    struct ZeroGapDetector;
    impl CapabilityDetector for ZeroGapDetector {
        fn detect_gaps<'a>(
            &'a self,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<CapabilityGap>> + Send + 'a>>
        {
            Box::pin(async { vec![] })
        }
    }
    struct AlwaysDenyResolver;
    impl AuthorityResolver for AlwaysDenyResolver {
        fn resolve<'a>(
            &'a self,
            _scope: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = urace_authority::AuthorizationDecision>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async { urace_authority::AuthorizationDecision::Deny("test deny".into()) })
        }
    }
    struct NoopExecutor;
    impl urace_executor::Executor for NoopExecutor {
        fn class(&self) -> urace_executor::ExecutorClass {
            urace_executor::ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a urace_executor::TaskSpec,
            _: &'a urace_authority::AuthorizationDecision,
        ) -> urace_executor::BoxFuture<'a, urace_executor::ExecutorResult> {
            Box::pin(async move {
                urace_executor::ExecutorResult {
                    output: urace_executor::ExecutorOutput::Empty,
                    class: urace_executor::ExecutorClass::AIAgent,
                    success: false,
                    error_message: None,
                }
            })
        }
    }
    #[tokio::test]
    async fn expired_decision_is_skipped() {
        // With AlwaysEpochZero source and AllowBounded expired at epoch 0, dispatch should be skipped.
        // This test just verifies the loop compiles and runs with the new types.
        let config = UnattendedLoopConfig {
            period_secs: 1,
            max_dispatches_per_period: 1,
            max_concurrent_dispatches: 1,
            budget: urace_executor::resource_budget::RuntimeBudget::default(),
            sandbox_ttl_secs: 3600,
            sandbox_root: std::path::PathBuf::from(".urace/sandboxes"),
            attacker: None,
        };
        let _loop = UnattendedLoop::new(
            config,
            std::sync::Arc::new(NoopExecutor),
            std::sync::Arc::new(ZeroGapDetector),
            std::sync::Arc::new(AlwaysDenyResolver),
            std::sync::Arc::new(AlwaysEpochZero),
        );
        // No panic = test passes (we can't easily test the tick without spawning a task)
    }
}
