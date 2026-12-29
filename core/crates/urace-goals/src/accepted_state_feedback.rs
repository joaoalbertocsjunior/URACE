//! Accepted-state feedback — generates follow-up goals when product state improves.
//!
//! When a contribution is accepted and product state changes, this module
//! compares before/after snapshots and suggests new improvement goals for
//! metrics that regressed or stagnated despite the accepted work.

use crate::auto_goals::AutoGoalEngine;
use crate::goal::GoalStore;
use crate::product_state_inspector::ProductStateSnapshot;

/// Derives follow-up goal suggestions from accepted-state deltas.
pub struct AcceptedStateFeedback;

impl AcceptedStateFeedback {
    /// Compare `before` and `after` snapshots; suggest new goals for metrics
    /// that did not improve as expected.
    ///
    /// Returns the number of follow-up goals created in `goal_store`.
    pub fn generate_followup_goals(
        before: &ProductStateSnapshot,
        after: &ProductStateSnapshot,
        engine: &AutoGoalEngine,
        goal_store: &GoalStore,
    ) -> usize {
        let mut created = 0usize;

        // If completed_goals did not increase and contribution_count did, suggest a debug goal.
        if after.contribution_count > before.contribution_count
            && after.completed_goals <= before.completed_goals
        {
            let suggestions = engine.suggest_goals(0, 1, 0); // 1 synthetic "failed sync" → debug goal
            for g in suggestions {
                if goal_store.create(g).is_ok() {
                    created += 1;
                }
            }
        }

        // For each KPI metric that regressed, suggest a repair goal via SignalIngester feedback.
        for (metric, &after_val) in &after.kpi_metrics {
            if let Some(&before_val) = before.kpi_metrics.get(metric) {
                if after_val < before_val {
                    // Metric regressed — suggest a goal to restore it.
                    let suggestions = engine.suggest_goals_with_templates(
                        1,
                        0,
                        0,
                        &[crate::auto_goals::GoalTemplate {
                            title: format!(
                                "Restore {metric} from {after_val:.2} to {before_val:.2}"
                            ),
                            description: format!(
                                "Metric {metric} regressed after last accepted contribution"
                            ),
                            target_metric: metric.clone(),
                            priority: 80.0,
                        }],
                    );
                    for g in suggestions {
                        if goal_store.create(g).is_ok() {
                            created += 1;
                        }
                    }
                }
            }
        }

        created
    }
}
