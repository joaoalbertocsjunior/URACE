//! Automatic goal generation from observed system state.
//!
//! Rule-based only — no ML, no inference, no executor calls.
//! Goals are suggestions; existing authority and validation still govern execution.

use crate::goal::{current_unix_secs, Goal, GoalStatus};
use uuid::Uuid;

/// Derive a deterministic goal ID from scope + title so identical suggestions
/// produce the same ID across runs — enables idempotent GoalStore replay.
pub(crate) fn deterministic_goal_id(prefix: &str, scope: &str, title: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("{scope}\x00{title}").as_bytes());
    format!("{prefix}-{}", hex::encode(&hash[..8]))
}

/// An operator-supplied goal template used as input to `suggest_goals_with_templates`.
///
/// Templates are defined in the runtime config (`goal_templates` array) and
/// merged with the auto-goal engine's built-in suggestions at runtime.
#[derive(Debug, Clone)]
pub struct GoalTemplate {
    pub title: String,
    pub description: String,
    pub target_metric: String,
    pub priority: f64,
}

/// Engine for generating goals from observed system state metrics.
pub struct AutoGoalEngine {
    scope_boosts: dashmap::DashMap<String, u8>,
}

impl AutoGoalEngine {
    pub fn new() -> Self {
        AutoGoalEngine {
            scope_boosts: dashmap::DashMap::new(),
        }
    }

    /// Record that feature tags were borrowed; boost priority of matching pending goals.
    pub fn handle_feature_borrowed(&self, tags: &[String], goal_store: &crate::goal::GoalStore) {
        for tag in tags {
            let boost = {
                let mut entry = self.scope_boosts.entry(tag.clone()).or_insert(0);
                *entry = entry.saturating_add(15).min(100);
                *entry
            };
            // Apply current accumulated boost (not just delta) to all matching goals.
            goal_store.boost_priority_for_scope(tag, 15);
            let _ = boost; // suppress unused warning
        }
    }

    /// Returns the accumulated priority boost for a scope (for testing).
    pub fn scope_boost(&self, scope: &str) -> u8 {
        self.scope_boosts.get(scope).map(|v| *v).unwrap_or(0)
    }

    /// Suggest goals based on observed state counters, with optional extra templates.
    ///
    /// Built-in rules (all rule-based, no ML):
    /// - `failed_syncs > 0`  → "resolve failed source syncs"
    /// - `sources_count == 0` → "configure at least one data source"
    /// - `pending_work > 10`  → "reduce pending work backlog"
    ///
    /// `extra_templates` is merged with the built-in suggestions. Each template
    /// generates a `Pending` goal using the template's `title` and `description`
    /// as the goal scope/title.
    ///
    /// Returns a list of `Pending` goals. The caller is responsible for
    /// deduplicating against existing goals before persisting.
    pub fn suggest_goals_with_templates(
        &self,
        sources_count: usize,
        failed_syncs: usize,
        pending_work: usize,
        extra_templates: &[GoalTemplate],
    ) -> Vec<Goal> {
        let mut goals = self.suggest_goals(sources_count, failed_syncs, pending_work);

        // Merge operator-defined templates.
        for tpl in extra_templates {
            if tpl.title.is_empty() {
                continue;
            }
            goals.push(Goal {
                goal_id: format!("tpl-{}-{}", tpl.target_metric, Uuid::new_v4()),
                title: tpl.title.clone(),
                scope: tpl.target_metric.clone(),
                status: GoalStatus::Pending,
                created_at: now_iso(),
                updated_at_secs: current_unix_secs(),
                created_by: Some("operator_template".to_string()),
                ..Default::default()
            });
        }

        goals
    }

    /// Suggest goals based on observed state counters.
    ///
    /// Rules (all rule-based, no ML):
    /// - `failed_syncs > 0`  → "resolve failed source syncs"
    /// - `sources_count == 0` → "configure at least one data source"
    /// - `pending_work > 10`  → "reduce pending work backlog"
    ///
    /// Returns a list of `Pending` goals. The caller is responsible for
    /// deduplicating against existing goals before persisting.
    pub fn suggest_goals(
        &self,
        sources_count: usize,
        failed_syncs: usize,
        pending_work: usize,
    ) -> Vec<Goal> {
        let mut goals = Vec::new();
        let now = now_iso();

        if failed_syncs > 0 {
            goals.push(Goal {
                goal_id: format!("auto-failed-syncs-{}", Uuid::new_v4()),
                title: format!(
                    "Resolve {} failed source sync{}",
                    failed_syncs,
                    if failed_syncs == 1 { "" } else { "s" }
                ),
                scope: "sources".to_owned(),
                status: GoalStatus::Pending,
                created_at: now.clone(),
                updated_at_secs: current_unix_secs(),
                created_by: Some("auto_goal_engine".to_string()),
                ..Default::default()
            });
        }

        if sources_count == 0 {
            goals.push(Goal {
                goal_id: format!("auto-no-sources-{}", Uuid::new_v4()),
                title: "Configure at least one data source".to_owned(),
                scope: "sources".to_owned(),
                status: GoalStatus::Pending,
                created_at: now.clone(),
                updated_at_secs: current_unix_secs(),
                created_by: Some("auto_goal_engine".to_string()),
                ..Default::default()
            });
        }

        if pending_work > 10 {
            goals.push(Goal {
                goal_id: format!("auto-work-backlog-{}", Uuid::new_v4()),
                title: format!(
                    "Reduce pending work backlog ({} tasks queued)",
                    pending_work
                ),
                scope: "work_market".to_owned(),
                status: GoalStatus::Pending,
                created_at: now,
                updated_at_secs: current_unix_secs(),
                created_by: Some("auto_goal_engine".to_string()),
                ..Default::default()
            });
        }

        goals
    }

    /// Create goals from executor outcome hints, §62z-gated per suggestion.
    ///
    /// Each accepted suggestion becomes a low-priority `Pending` goal (goal_id
    /// prefixed `outcome-`). Denied suggestions are silently skipped.
    /// `parent_trigger_chain`: the calling goal's trigger_chain, forwarded to children.
    /// `outcome_record_id`: the record ID of the outcome that produced this suggestion.
    pub fn suggest_from_outcomes(
        &self,
        suggestions: &[crate::outcome_miner::GoalSuggestion],
        goal_store: &crate::goal::GoalStore,
    ) {
        self.suggest_from_outcomes_with_chain(suggestions, goal_store, &[], None);
    }

    /// Like `suggest_from_outcomes` but threads provenance fields into created goals.
    pub fn suggest_from_outcomes_with_chain(
        &self,
        suggestions: &[crate::outcome_miner::GoalSuggestion],
        goal_store: &crate::goal::GoalStore,
        parent_trigger_chain: &[String],
        outcome_record_id: Option<&str>,
    ) {
        use urace_authority::authority::{
            resolve_with_config, AuthorityConfig, BudgetWindow, Objective,
        };
        use urace_types::AuthorityOutcome;

        let config = AuthorityConfig::default();
        let budget = BudgetWindow::unlimited();

        for suggestion in suggestions {
            let obj = Objective {
                id: None,
                scope: "implementation".into(),
                title: format!("outcome goal: {}", suggestion.title),
                reason: Some("synthesised from executor output".into()),
                necessity_evidence: None,
                lower_impact_route_sufficient: Some(true),
                subset_ref: None,
            };
            let resolution = resolve_with_config(&obj, &config, None, &[], &budget);
            if !matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
                continue;
            }
            // Sprint 229: deterministic ID so replay deduplicates identical suggestions.
            let goal_id = deterministic_goal_id("outcome", &suggestion.scope, &suggestion.title);
            let mut chain: Vec<String> = parent_trigger_chain.to_vec();
            if let Some(record_id) = outcome_record_id {
                chain.push(record_id.to_string());
            }
            let goal = Goal {
                goal_id,
                title: suggestion.title.clone(),
                scope: suggestion.scope.clone(),
                status: GoalStatus::Pending,
                created_at: now_iso(),
                updated_at_secs: current_unix_secs(),
                created_by: Some("auto_goal_engine".to_string()),
                trigger_chain: chain,
                ..Default::default()
            };
            // Best-effort: skip if store fails (non-critical path).
            let _ = goal_store.create(goal);
        }
    }

    /// Create a goal from a market price signal. Sets `market_signal_id` for provenance.
    pub fn suggest_goal_from_market_signal(&self, signal_id: &str, capability: &str) -> Goal {
        Goal {
            goal_id: format!("market-signal-{}-{}", capability, Uuid::new_v4()),
            title: format!("Improve cost efficiency for capability: {capability}"),
            scope: capability.to_string(),
            status: GoalStatus::Pending,
            created_at: now_iso(),
            updated_at_secs: current_unix_secs(),
            created_by: Some("market_signal".to_string()),
            market_signal_id: Some(signal_id.to_string()),
            trigger_chain: vec![signal_id.to_string()],
            ..Default::default()
        }
    }
}

impl Default for AutoGoalEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("epoch-{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_issues_no_goals() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(2, 0, 0);
        assert!(goals.is_empty());
    }

    #[test]
    fn failed_syncs_generates_goal() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(1, 3, 0);
        assert_eq!(goals.len(), 1);
        assert!(goals[0].title.contains("failed source sync"));
        assert_eq!(goals[0].scope, "sources");
    }

    #[test]
    fn no_sources_generates_goal() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(0, 0, 0);
        assert_eq!(goals.len(), 1);
        assert!(goals[0].title.contains("data source"));
    }

    #[test]
    fn large_pending_work_generates_goal() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(1, 0, 11);
        assert_eq!(goals.len(), 1);
        assert_eq!(goals[0].scope, "work_market");
    }

    #[test]
    fn multiple_issues_multiple_goals() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(0, 2, 15);
        // No sources → 1, failed syncs → 1, large backlog → 1 = 3 total.
        assert_eq!(goals.len(), 3);
    }

    #[test]
    fn all_goals_start_pending() {
        let engine = AutoGoalEngine::new();
        let goals = engine.suggest_goals(0, 1, 11);
        assert!(goals.iter().all(|g| g.status == GoalStatus::Pending));
    }
}
