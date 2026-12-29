//! Product improvement loop — the operational core of URACE's autonomous promise.
//!
//! An `ImprovementLoop` runs cycles: measure → generate task → execute → measure
//! → record delta → update planner. Each cycle either improves the product metric
//! or records a failed attempt. The loop does not require human input per cycle.
//!
//! # Autonomy gate
//! The loop uses a `SessionBudget` from `urace-authority`. Qualifying actions
//! (goal creation, spending) are gated by §62z. Per-task execution is
//! `scope = "implementation"` — standard authority, within the session budget.
//!
//! # Exit conditions
//! - `max_cycles` reached
//! - Goal threshold met (`ProductGoal::threshold_met`)
//! - Session budget exhausted → caller must obtain new authorisation

use crate::watchdog::LoopWatchdog;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use thiserror::Error;
use urace_authority::authority::{resolve_with_budget, Objective, SessionBudget};
use urace_benchmarking::benchmark_runner::{record_kpi, KpiDashboard};
use urace_executor::{ExecutionRequest, ExecutorPool, ResourceLimits};
use urace_goals::planner_model::PlannerModel;
use urace_goals::product_goal::{ProductDeltaRecord, ProductGoal};
use urace_ledger::{Journal, JournalError, KarmaLedger};
use urace_settlement::settlement_manager::SettlementManager;
use urace_types::AuthorityOutcome;

#[derive(Debug, Error)]
pub enum LoopError {
    #[error("authority denied: {0}")]
    AuthorityDenied(String),
    #[error("session budget exhausted after {0} cycles")]
    BudgetExhausted(u64),
    #[error("executor error: {0}")]
    Executor(String),
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("stall detected: no cycle completed in {0} seconds")]
    StallDetected(u64),
}

/// A single improvement cycle result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CycleOutcome {
    pub cycle_number: u64,
    pub task_type: String,
    pub approved: bool,
    pub prior_metric: f64,
    pub current_metric: f64,
    /// Signed delta (positive = improvement).
    pub product_delta: f64,
    pub is_improvement: bool,
    /// Was this cycle autonomous (true) or required human confirmation (false)?
    pub autonomous: bool,
    pub recorded_at: String,
}

/// Configuration for an `ImprovementLoop` run.
pub struct LoopConfig {
    pub max_cycles: u64,
    pub authority_config: HashMap<String, serde_json::Value>,
    pub session_budget: SessionBudget,
}

/// Metric sampler — the loop calls this before and after task execution.
/// In production this would call a source adapter. Here it is a trait
/// so tests can inject a deterministic sampler.
pub trait MetricSampler: Send + Sync {
    /// Return the current value of `goal.metric` for the product at `product_id`.
    fn sample(&self, product_id: &str, metric: &str) -> f64;
}

/// Task generator — produces the code/change to execute for each cycle.
/// Production implementation calls the LLM executor; this trait allows
/// deterministic injection in tests.
pub trait TaskGenerator: Send + Sync {
    /// Return (task_type, code) for the next improvement attempt.
    fn generate(&self, product_id: &str, goal: &ProductGoal, cycle: u64) -> (String, String);
}

/// Minimum active peers required for the loop to consider the network healthy.
pub const MIN_HEALTHY_PEER_COUNT: usize = 2;

/// Network health status reported to the loop before each cycle.
#[derive(Debug, Clone, PartialEq)]
pub enum NetworkHealthStatus {
    Healthy { active_peers: usize },
    Degraded { active_peers: usize },
}

impl NetworkHealthStatus {
    pub fn is_healthy(&self) -> bool {
        matches!(self, NetworkHealthStatus::Healthy { .. })
    }

    pub fn active_peers(&self) -> usize {
        match self {
            NetworkHealthStatus::Healthy { active_peers } => *active_peers,
            NetworkHealthStatus::Degraded { active_peers } => *active_peers,
        }
    }
}

/// Injectable network health checker.
///
/// Production implementation wraps a `KademliaTable`. Tests inject a stub.
pub trait NetworkHealthChecker: Send + Sync {
    fn check(&self) -> NetworkHealthStatus;
}

/// The improvement loop.
pub struct ImprovementLoop {
    pub product_id: String,
    pub goal: ProductGoal,
    executor_pool: ExecutorPool,
    journal: Journal,
    /// Optional stall watchdog. When set, the loop checks for stalls after each cycle.
    pub watchdog: Option<Arc<LoopWatchdog>>,
    /// Optional karma ledger. When set, global and pairwise karma are updated after each
    /// qualifying acceptance (score_delta > 0).
    pub karma_ledger: Option<KarmaLedger>,
    /// Optional settlement manager. When set, calls settle() after each qualifying acceptance.
    pub settlement_manager: Option<SettlementManager>,
    /// Optional network health checker. When set, each cycle checks network health before
    /// execution. Degraded network is logged but does not halt the loop.
    pub network_health_checker: Option<Box<dyn NetworkHealthChecker>>,
    /// Optional KPI dashboard. When set, improvement metrics are recorded after each cycle.
    pub kpi_dashboard: Option<Arc<Mutex<KpiDashboard>>>,
}

impl ImprovementLoop {
    pub fn new(
        product_id: impl Into<String>,
        goal: ProductGoal,
        executor_pool: ExecutorPool,
        journal: Journal,
    ) -> Self {
        ImprovementLoop {
            product_id: product_id.into(),
            goal,
            executor_pool,
            journal,
            watchdog: None,
            karma_ledger: None,
            settlement_manager: None,
            network_health_checker: None,
            kpi_dashboard: None,
        }
    }

    /// Construct a loop with a watchdog attached.
    pub fn with_watchdog(
        product_id: impl Into<String>,
        goal: ProductGoal,
        executor_pool: ExecutorPool,
        journal: Journal,
        watchdog: Arc<LoopWatchdog>,
    ) -> Self {
        ImprovementLoop {
            product_id: product_id.into(),
            goal,
            executor_pool,
            journal,
            watchdog: Some(watchdog),
            karma_ledger: None,
            settlement_manager: None,
            network_health_checker: None,
            kpi_dashboard: None,
        }
    }

    /// Attach a karma ledger to this loop.
    pub fn with_karma_ledger(mut self, ledger: KarmaLedger) -> Self {
        self.karma_ledger = Some(ledger);
        self
    }

    /// Attach a settlement manager to this loop.
    pub fn with_settlement_manager(mut self, manager: SettlementManager) -> Self {
        self.settlement_manager = Some(manager);
        self
    }

    /// Attach a network health checker to this loop.
    pub fn with_network_health_checker(mut self, checker: Box<dyn NetworkHealthChecker>) -> Self {
        self.network_health_checker = Some(checker);
        self
    }

    /// Attach a KPI dashboard for recording improvement metrics after each cycle.
    pub fn with_kpi_dashboard(mut self, dashboard: Arc<Mutex<KpiDashboard>>) -> Self {
        self.kpi_dashboard = Some(dashboard);
        self
    }

    /// Run up to `config.max_cycles` improvement cycles.
    ///
    /// Returns the list of cycle outcomes. The loop halts early if:
    /// - the goal threshold is met
    /// - the session budget is exhausted
    /// - an unrecoverable executor error occurs
    pub fn run(
        &mut self,
        config: &mut LoopConfig,
        sampler: &dyn MetricSampler,
        generator: &dyn TaskGenerator,
        planner: &mut PlannerModel,
    ) -> Result<Vec<CycleOutcome>, LoopError> {
        let mut outcomes: Vec<CycleOutcome> = Vec::new();
        let mut cycle = 0u64;

        while cycle < config.max_cycles {
            // Check for stall before attempting the next cycle.
            if let Some(ref wd) = self.watchdog {
                if let Some(crate::watchdog::WatchdogEvent::StallDetected {
                    secs_since_last_cycle,
                    ..
                }) = wd.check_stall()
                {
                    self.journal.append(
                        "watchdog_stall",
                        serde_json::json!({
                            "product_id": self.product_id,
                            "secs_since_last_cycle": secs_since_last_cycle,
                            "cycle": cycle,
                        }),
                    )?;
                    return Err(LoopError::StallDetected(secs_since_last_cycle));
                }
            }

            cycle += 1;
            let cycle_start = Instant::now();

            // Phase 6: Network health check — log degraded state but do not halt.
            if let Some(ref checker) = self.network_health_checker {
                let health = checker.check();
                if !health.is_healthy() {
                    self.journal.append(
                        "network_degraded",
                        serde_json::json!({
                            "product_id": self.product_id,
                            "cycle": cycle,
                            "active_peers": health.active_peers(),
                            "min_required": MIN_HEALTHY_PEER_COUNT,
                        }),
                    )?;
                    tracing::warn!(
                        cycle,
                        active_peers = health.active_peers(),
                        "network degraded — proceeding with local execution"
                    );
                }
            }

            // Authority gate for this execution cycle (scope = implementation).
            let objective = Objective {
                id: Some(format!("cycle-{cycle}")),
                scope: "implementation".into(),
                title: format!(
                    "autonomous improvement cycle {} for product {}",
                    cycle, self.product_id
                ),
                reason: Some(format!("optimising {}", self.goal.metric)),
                necessity_evidence: None,
                lower_impact_route_sufficient: None,
                subset_ref: None,
            };

            let resolution = resolve_with_budget(
                &objective,
                &config.authority_config,
                None,
                &[],
                Some(&mut config.session_budget),
            );

            let autonomous = resolution.outcome == AuthorityOutcome::AutonomouslyAuthorized;
            if !autonomous {
                if resolution.outcome == AuthorityOutcome::Denied {
                    return Err(LoopError::AuthorityDenied(resolution.basis));
                }
                // RequiresAuthoritativeDecision or Unresolved → budget exhausted or watchdog
                return Err(LoopError::BudgetExhausted(cycle - 1));
            }

            // Sample metric before change.
            let prior = sampler.sample(&self.product_id, &self.goal.metric);

            // Generate task.
            let (task_type, code) = generator.generate(&self.product_id, &self.goal, cycle);

            // Execute.
            let executor_id = format!("loop-{cycle}");
            let exec_result = self.executor_pool.submit(ExecutionRequest {
                executor_id: executor_id.clone(),
                scope: "implementation".into(),
                code,
                resource_limits: ResourceLimits::default(),
                context_source: None,
            });

            // Phase 0-A: security risk gate — block admission if risk is High or Critical.
            let security_blocked = match &exec_result {
                Ok(r) if r.security_risk.is_blocking() => {
                    self.journal.append(
                        "security_risk_blocked",
                        serde_json::json!({
                            "product_id": self.product_id,
                            "executor_id": executor_id,
                            "cycle": cycle,
                            "risk_level": format!("{:?}", r.security_risk),
                        }),
                    )?;
                    true
                }
                _ => false,
            };
            let approved = if security_blocked {
                false
            } else {
                exec_result.map(|r| r.success).unwrap_or(false)
            };

            // Sample metric after change (only meaningful if approved).
            let current = if approved {
                sampler.sample(&self.product_id, &self.goal.metric)
            } else {
                prior
            };

            // Record delta.
            let record = ProductDeltaRecord::new(&self.goal, "loop", &task_type, prior, current);

            // Update planner model.
            if let Err(e) = planner.record_feedback(&task_type, approved) {
                tracing::warn!("planner model update failed: {e}");
            }

            // Write to journal.
            let outcome = CycleOutcome {
                cycle_number: cycle,
                task_type: task_type.clone(),
                approved,
                prior_metric: prior,
                current_metric: current,
                product_delta: record.delta,
                is_improvement: record.is_improvement,
                autonomous,
                recorded_at: now_iso(),
            };
            self.journal
                .append("improvement_cycle", serde_json::to_value(&outcome)?)?;

            // Phase 0-B: karma update after qualifying acceptance.
            if record.is_improvement && record.delta > 0.0 {
                if let Some(ref mut karma) = self.karma_ledger {
                    let delta_int = record.delta.round() as i64;
                    let _ = karma.update_global(&executor_id, delta_int, cycle);
                    let _ = karma.update_pairwise(&self.product_id, &executor_id, delta_int, cycle);
                }
                // Phase 2-C: settle payment to executor after qualifying acceptance.
                if let Some(ref sm) = self.settlement_manager {
                    let work_ref = format!("cycle-{cycle}-{}", self.product_id);
                    let result = sm.settle(record.delta.round() as i64, &executor_id, &work_ref);
                    self.journal.append(
                        "settlement",
                        serde_json::json!({
                            "product_id": self.product_id,
                            "executor_id": executor_id,
                            "cycle": cycle,
                            "status": result.status,
                            "tx_hash": result.tx_hash,
                            "rail": format!("{:?}", result.rail),
                        }),
                    )?;
                }
            }

            // Phase 8: Record KPI metrics into the benchmark dashboard.
            if let Some(ref dash) = self.kpi_dashboard {
                if let Ok(mut d) = dash.lock() {
                    record_kpi(&mut d, "product_delta", record.delta);
                    // velocity_ratio: approved cycles / total cycles so far
                    let approved_so_far = outcomes.iter().filter(|o| o.approved).count() as f64;
                    let total_so_far = (outcomes.len() + 1) as f64; // +1 for current cycle
                    record_kpi(&mut d, "velocity_ratio", approved_so_far / total_so_far);
                    d.phases_run.push(format!("cycle-{cycle}"));
                }
            }

            // Record cycle completion with the watchdog.
            if let Some(ref wd) = self.watchdog {
                let duration_ms = cycle_start.elapsed().as_millis() as u64;
                wd.record_cycle_completed(cycle, duration_ms);
            }

            let threshold_met = self.goal.threshold_met(current);
            outcomes.push(outcome);

            if threshold_met {
                break;
            }
        }

        Ok(outcomes)
    }
}

/// Compute autonomy rate: fraction of cycles that were autonomous.
pub fn autonomy_rate(outcomes: &[CycleOutcome]) -> f64 {
    if outcomes.is_empty() {
        return 0.0;
    }
    let autonomous = outcomes.iter().filter(|o| o.autonomous).count();
    autonomous as f64 / outcomes.len() as f64
}

/// Count cycles with is_improvement = true.
pub fn improvement_count(outcomes: &[CycleOutcome]) -> usize {
    outcomes.iter().filter(|o| o.is_improvement).count()
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use tempfile::NamedTempFile;
    use urace_goals::product_goal::GoalDirection;

    struct SteppingMetric {
        value: Arc<AtomicU64>,
    }
    impl MetricSampler for SteppingMetric {
        fn sample(&self, _product_id: &str, _metric: &str) -> f64 {
            self.value.load(Ordering::SeqCst) as f64 / 100.0
        }
    }

    struct AlwaysImprovingGenerator {
        value: Arc<AtomicU64>,
    }
    impl TaskGenerator for AlwaysImprovingGenerator {
        fn generate(&self, _pid: &str, _goal: &ProductGoal, _cycle: u64) -> (String, String) {
            // Advance the metric by 1 each cycle.
            self.value.fetch_add(1, Ordering::SeqCst);
            // Simple python that exits 0 (approved)
            ("lint_fix".into(), "print('ok')".into())
        }
    }

    fn make_authority_config() -> HashMap<String, serde_json::Value> {
        let mut m = HashMap::new();
        m.insert(
            "delegated".into(),
            serde_json::json!(["local implementation changes"]),
        );
        m.insert("reserved".into(), serde_json::json!([]));
        m
    }

    #[test]
    fn loop_runs_and_records_improvements() {
        let metric_val = Arc::new(AtomicU64::new(80)); // start at 0.80
        let journal_f = NamedTempFile::new().unwrap();
        let planner_f = NamedTempFile::new().unwrap();

        let goal =
            ProductGoal::new("test_pass_rate", GoalDirection::Maximize, None, 0.005).unwrap();
        let journal = Journal::open(journal_f.path(), [0u8; 32]).unwrap();
        let pool = ExecutorPool::new(make_authority_config(), vec![]);

        let sampler = SteppingMetric {
            value: Arc::clone(&metric_val),
        };
        let generator = AlwaysImprovingGenerator {
            value: Arc::clone(&metric_val),
        };

        let mut planner = PlannerModel::open(planner_f.path(), [0u8; 32]).unwrap();
        let mut lp = ImprovementLoop::new("prod-1", goal, pool, journal);

        let mut config = LoopConfig {
            max_cycles: 5,
            authority_config: make_authority_config(),
            session_budget: SessionBudget::new(1000, "test-session"),
        };

        let outcomes = lp
            .run(&mut config, &sampler, &generator, &mut planner)
            .unwrap();
        assert_eq!(outcomes.len(), 5);
        // All cycles are autonomous
        assert!(outcomes.iter().all(|o| o.autonomous));
        // Autonomy rate = 1.0
        assert!((autonomy_rate(&outcomes) - 1.0).abs() < 1e-9);
    }

    struct DegradedNetwork;
    impl NetworkHealthChecker for DegradedNetwork {
        fn check(&self) -> NetworkHealthStatus {
            NetworkHealthStatus::Degraded { active_peers: 0 }
        }
    }

    struct HealthyNetwork;
    impl NetworkHealthChecker for HealthyNetwork {
        fn check(&self) -> NetworkHealthStatus {
            NetworkHealthStatus::Healthy { active_peers: 50 }
        }
    }

    #[test]
    fn degraded_network_logs_but_loop_continues() {
        let metric_val = Arc::new(AtomicU64::new(80));
        let journal_f = NamedTempFile::new().unwrap();
        let planner_f = NamedTempFile::new().unwrap();

        let goal =
            ProductGoal::new("test_pass_rate", GoalDirection::Maximize, None, 0.005).unwrap();
        let journal = Journal::open(journal_f.path(), [0u8; 32]).unwrap();
        let pool = ExecutorPool::new(make_authority_config(), vec![]);

        let sampler = SteppingMetric {
            value: Arc::clone(&metric_val),
        };
        let generator = AlwaysImprovingGenerator {
            value: Arc::clone(&metric_val),
        };

        let mut planner = PlannerModel::open(planner_f.path(), [0u8; 32]).unwrap();
        let mut lp = ImprovementLoop::new("prod-net", goal, pool, journal)
            .with_network_health_checker(Box::new(DegradedNetwork));

        let mut config = LoopConfig {
            max_cycles: 3,
            authority_config: make_authority_config(),
            session_budget: SessionBudget::new(1000, "net-test"),
        };

        // Degraded network must NOT halt the loop — it logs and continues.
        let outcomes = lp
            .run(&mut config, &sampler, &generator, &mut planner)
            .unwrap();
        assert_eq!(
            outcomes.len(),
            3,
            "loop should complete all cycles despite degraded network"
        );
    }

    #[test]
    fn healthy_network_runs_normally() {
        let metric_val = Arc::new(AtomicU64::new(50));
        let journal_f = NamedTempFile::new().unwrap();
        let planner_f = NamedTempFile::new().unwrap();

        let goal = ProductGoal::new("score", GoalDirection::Maximize, None, 0.001).unwrap();
        let journal = Journal::open(journal_f.path(), [0u8; 32]).unwrap();
        let pool = ExecutorPool::new(make_authority_config(), vec![]);

        let sampler = SteppingMetric {
            value: Arc::clone(&metric_val),
        };
        let generator = AlwaysImprovingGenerator {
            value: Arc::clone(&metric_val),
        };

        let mut planner = PlannerModel::open(planner_f.path(), [0u8; 32]).unwrap();
        let mut lp = ImprovementLoop::new("prod-healthy", goal, pool, journal)
            .with_network_health_checker(Box::new(HealthyNetwork));

        let mut config = LoopConfig {
            max_cycles: 2,
            authority_config: make_authority_config(),
            session_budget: SessionBudget::new(1000, "healthy-test"),
        };

        let outcomes = lp
            .run(&mut config, &sampler, &generator, &mut planner)
            .unwrap();
        assert_eq!(outcomes.len(), 2);
    }

    #[test]
    fn kpi_dashboard_records_metrics() {
        use std::sync::Mutex;
        use urace_benchmarking::benchmark_runner::new_dashboard;

        let metric_val = Arc::new(AtomicU64::new(80));
        let journal_f = NamedTempFile::new().unwrap();
        let planner_f = NamedTempFile::new().unwrap();

        let goal =
            ProductGoal::new("test_pass_rate", GoalDirection::Maximize, None, 0.005).unwrap();
        let journal = Journal::open(journal_f.path(), [0u8; 32]).unwrap();
        let pool = ExecutorPool::new(make_authority_config(), vec![]);

        let sampler = SteppingMetric {
            value: Arc::clone(&metric_val),
        };
        let generator = AlwaysImprovingGenerator {
            value: Arc::clone(&metric_val),
        };

        let mut planner = PlannerModel::open(planner_f.path(), [0u8; 32]).unwrap();
        let dashboard = Arc::new(Mutex::new(new_dashboard(false)));

        let mut lp = ImprovementLoop::new("prod-bench", goal, pool, journal)
            .with_kpi_dashboard(Arc::clone(&dashboard));

        let mut config = LoopConfig {
            max_cycles: 3,
            authority_config: make_authority_config(),
            session_budget: SessionBudget::new(1000, "bench-test"),
        };

        lp.run(&mut config, &sampler, &generator, &mut planner)
            .unwrap();

        let d = dashboard.lock().unwrap();
        assert!(
            d.kpis.contains_key("product_delta"),
            "product_delta KPI must be recorded"
        );
        assert!(
            d.kpis.contains_key("velocity_ratio"),
            "velocity_ratio KPI must be recorded"
        );
        assert_eq!(
            d.phases_run.len(),
            3,
            "3 cycles must be recorded in phases_run"
        );
    }
}
