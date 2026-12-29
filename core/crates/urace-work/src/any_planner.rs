//! Unified planner — uses whichever AI providers are available, picks cheapest capable.
//!
//! When both Claude and Codex are available, `compound_plan` runs both and merges results.
//! When only one is available, `maybe_plan` delegates to it.
//! When neither is available, `maybe_plan` returns `Ok(None)` (stub mode).

use crate::codex_planner::{CodexError, CodexPlanner};
use crate::planner::{ClaudeAutoPlanner, ClaudeError};
use serde_json::Value;

/// Which planner provider is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannerKind {
    Claude,
    Codex,
    Stub,
}

/// Errors from [`AnyPlanner`].
#[derive(Debug)]
pub enum PlannerError {
    /// All available providers failed with hard errors.
    AllProvidersFailed,
    /// Plan output could not be parsed.
    ParseError(String),
}

impl std::fmt::Display for PlannerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlannerError::AllProvidersFailed => write!(f, "all AI providers failed"),
            PlannerError::ParseError(msg) => write!(f, "plan parse error: {msg}"),
        }
    }
}

impl std::error::Error for PlannerError {}

/// Unified planner that delegates to Claude, Codex, or both.
pub struct AnyPlanner {
    claude: Option<ClaudeAutoPlanner>,
    codex: Option<CodexPlanner>,
}

impl AnyPlanner {
    /// Construct by probing both providers from environment variables.
    ///
    /// Logs at INFO which providers are active.
    pub fn new_from_env(replan_secs: u64) -> Self {
        let claude = match ClaudeAutoPlanner::new_from_env(replan_secs) {
            Ok(p) => {
                tracing::info!("AnyPlanner: Claude provider active");
                Some(p)
            }
            Err(_) => {
                tracing::info!("AnyPlanner: Claude provider not available (ANTHROPIC_API_KEY missing or invalid)");
                None
            }
        };

        let codex = match CodexPlanner::new_from_env(replan_secs) {
            Ok(p) => {
                tracing::info!("AnyPlanner: Codex/OpenAI provider active");
                Some(p)
            }
            Err(_) => {
                tracing::info!(
                    "AnyPlanner: Codex provider not available (OPENAI_API_KEY missing or invalid)"
                );
                None
            }
        };

        if claude.is_none() && codex.is_none() {
            tracing::warn!("AnyPlanner: no AI providers available — running in stub mode");
        }

        AnyPlanner { claude, codex }
    }

    /// Construct with an explicit Claude provider (useful for testing with a mock URL).
    pub fn with_claude(claude: ClaudeAutoPlanner) -> Self {
        AnyPlanner {
            claude: Some(claude),
            codex: None,
        }
    }

    /// Generate a plan using the most suitable available provider.
    ///
    /// Selection logic:
    /// - Single provider available: use it.
    /// - Both available:
    ///   - `task_type == "code"` → prefer Codex (better HumanEval, cheaper).
    ///   - `task_type == "reasoning"` → prefer Claude.
    ///   - Otherwise → call both and merge (see [`AnyPlanner::compound_plan`]).
    /// - Neither available: `Ok(None)`.
    pub fn maybe_plan(
        &self,
        goals: &[Value],
        metrics: &Value,
        ctx: &str,
        task_type: &str,
    ) -> Result<Option<Value>, PlannerError> {
        match (&self.claude, &self.codex) {
            (None, None) => Ok(None),

            (Some(claude), None) => {
                let goals_json = serde_json::json!(goals);
                claude_plan(claude, &goals_json, metrics)
            }

            (None, Some(codex)) => codex_plan(codex, goals, metrics, ctx),

            (Some(claude), Some(codex)) => match task_type {
                "code" => {
                    // Prefer Codex for code — better HumanEval, cheaper.
                    match codex_plan(codex, goals, metrics, ctx)? {
                        Some(p) => Ok(Some(p)),
                        None => {
                            let goals_json = serde_json::json!(goals);
                            claude_plan(claude, &goals_json, metrics)
                        }
                    }
                }
                "reasoning" => {
                    // Prefer Claude for reasoning.
                    let goals_json = serde_json::json!(goals);
                    match claude_plan(claude, &goals_json, metrics)? {
                        Some(p) => Ok(Some(p)),
                        None => codex_plan(codex, goals, metrics, ctx),
                    }
                }
                _ => {
                    // For all other task types, merge both plans.
                    self.compound_plan(goals, metrics, ctx)
                }
            },
        }
    }

    /// Run both providers and merge their plans (dedup by title).
    ///
    /// When both are available:
    /// - Runs Claude and Codex in sequence.
    /// - Merges task arrays from both, deduplicating by exact `title` match.
    /// - Returns a combined JSON array.
    ///
    /// Returns `Ok(None)` if neither provider returns a plan this cycle.
    pub fn compound_plan(
        &self,
        goals: &[Value],
        metrics: &Value,
        ctx: &str,
    ) -> Result<Option<Value>, PlannerError> {
        let goals_json = serde_json::json!(goals);

        let claude_result = match &self.claude {
            Some(c) => claude_plan(c, &goals_json, metrics)?,
            None => None,
        };

        let codex_result = match &self.codex {
            Some(c) => codex_plan(c, goals, metrics, ctx)?,
            None => None,
        };

        match (claude_result, codex_result) {
            (None, None) => Ok(None),
            (Some(p), None) | (None, Some(p)) => Ok(Some(p)),
            (Some(claude_plan), Some(codex_plan)) => Ok(Some(merge_plans(claude_plan, codex_plan))),
        }
    }

    /// Like `maybe_plan` but passes an operator intent constraint to the LLM system prompt.
    pub fn maybe_plan_with_intent(
        &self,
        goals: &[Value],
        metrics: &Value,
        ctx: &str,
        task_type: &str,
        intent_constraint: Option<&str>,
    ) -> Result<Option<Value>, PlannerError> {
        match (&self.claude, &self.codex) {
            (None, None) => Ok(None),
            (Some(claude), None) => {
                let goals_json = serde_json::json!(goals);
                claude_plan_with_intent(claude, &goals_json, metrics, intent_constraint)
            }
            (None, Some(codex)) => codex_plan(codex, goals, metrics, ctx),
            (Some(claude), Some(_codex)) => match task_type {
                "code" => self.maybe_plan(goals, metrics, ctx, task_type),
                _ => {
                    let goals_json = serde_json::json!(goals);
                    claude_plan_with_intent(claude, &goals_json, metrics, intent_constraint)
                }
            },
        }
    }

    /// Like `compound_plan` but passes an operator intent constraint to Claude.
    pub fn compound_plan_with_intent(
        &self,
        goals: &[Value],
        metrics: &Value,
        ctx: &str,
        intent_constraint: Option<&str>,
    ) -> Result<Option<Value>, PlannerError> {
        let goals_json = serde_json::json!(goals);

        let claude_result = match &self.claude {
            Some(c) => claude_plan_with_intent(c, &goals_json, metrics, intent_constraint)?,
            None => None,
        };
        let codex_result = match &self.codex {
            Some(c) => codex_plan(c, goals, metrics, ctx)?,
            None => None,
        };

        match (claude_result, codex_result) {
            (None, None) => Ok(None),
            (Some(p), None) | (None, Some(p)) => Ok(Some(p)),
            (Some(cp), Some(dp)) => Ok(Some(merge_plans(cp, dp))),
        }
    }

    /// Return the list of currently-active provider kinds.
    pub fn active_planners(&self) -> Vec<PlannerKind> {
        let mut kinds = Vec::new();
        if self.claude.is_some() {
            kinds.push(PlannerKind::Claude);
        }
        if self.codex.is_some() {
            kinds.push(PlannerKind::Codex);
        }
        if kinds.is_empty() {
            kinds.push(PlannerKind::Stub);
        }
        kinds
    }

    /// True if both Claude and Codex are available.
    pub fn is_dual_provider(&self) -> bool {
        self.claude.is_some() && self.codex.is_some()
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn claude_plan_with_intent(
    claude: &ClaudeAutoPlanner,
    goals: &Value,
    metrics: &Value,
    intent_constraint: Option<&str>,
) -> Result<Option<Value>, PlannerError> {
    use crate::implementation_sequence::PlanningContext;
    match claude.maybe_plan_with_intent(
        goals,
        metrics,
        &PlanningContext::default(),
        intent_constraint,
    ) {
        Ok(Some(seq_plan)) => {
            let arr: Vec<Value> = seq_plan
                .tasks
                .into_iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "status": format!("{:?}", t.status).to_lowercase(),
                        "dependencies": t.dependencies,
                        "action_recommendation": t.action_recommendation,
                    })
                })
                .collect();
            Ok(Some(Value::Array(arr)))
        }
        Ok(None) => Ok(None),
        Err(crate::planner::ClaudeError::InvalidApiKey) => {
            tracing::error!("AnyPlanner: Claude API key invalid");
            Ok(None)
        }
        Err(e) => {
            tracing::warn!("AnyPlanner: Claude plan (with intent) failed: {e}");
            Ok(None)
        }
    }
}

fn claude_plan(
    claude: &ClaudeAutoPlanner,
    goals: &Value,
    metrics: &Value,
) -> Result<Option<Value>, PlannerError> {
    use crate::implementation_sequence::PlanningContext;
    match claude.maybe_plan(goals, metrics, &PlanningContext::default()) {
        Ok(Some(seq_plan)) => {
            // Convert SequencePlan → JSON array of task objects.
            let arr: Vec<Value> = seq_plan
                .tasks
                .into_iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "status": format!("{:?}", t.status).to_lowercase(),
                        "dependencies": t.dependencies,
                        "action_recommendation": t.action_recommendation,
                    })
                })
                .collect();
            Ok(Some(Value::Array(arr)))
        }
        Ok(None) => Ok(None),
        Err(ClaudeError::InvalidApiKey) => {
            tracing::error!("AnyPlanner: Claude API key invalid");
            Ok(None)
        }
        Err(e) => {
            tracing::warn!("AnyPlanner: Claude plan failed: {e}");
            Ok(None)
        }
    }
}

fn codex_plan(
    codex: &CodexPlanner,
    goals: &[Value],
    metrics: &Value,
    ctx: &str,
) -> Result<Option<Value>, PlannerError> {
    match codex.maybe_plan(goals, metrics, ctx) {
        Ok(opt) => Ok(opt),
        Err(CodexError::InvalidApiKey) => {
            tracing::error!("AnyPlanner: Codex API key invalid");
            Ok(None)
        }
        Err(CodexError::RateLimited) => {
            tracing::warn!("AnyPlanner: Codex rate limited");
            Ok(None)
        }
        Err(e) => {
            tracing::warn!("AnyPlanner: Codex plan failed: {e}");
            Ok(None)
        }
    }
}

/// Merge two plan JSON values (arrays or objects with "tasks" array).
/// Deduplicates tasks by exact `title` match.
fn merge_plans(a: Value, b: Value) -> Value {
    let tasks_a = extract_tasks(a);
    let tasks_b = extract_tasks(b);

    let mut seen_titles: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut merged: Vec<Value> = Vec::new();

    for task in tasks_a.into_iter().chain(tasks_b) {
        let title = task
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Dedup by title: if title is non-empty and already seen, skip.
        if !title.is_empty() && !seen_titles.insert(title.clone()) {
            continue;
        }
        merged.push(task);
    }

    Value::Array(merged)
}

/// Extract the tasks array from a plan value.
/// Accepts: JSON array directly, or object with a "tasks" key.
fn extract_tasks(plan: Value) -> Vec<Value> {
    match plan {
        Value::Array(arr) => arr,
        Value::Object(ref obj) => {
            if let Some(Value::Array(arr)) = obj.get("tasks") {
                arr.clone()
            } else {
                vec![plan]
            }
        }
        other => vec![other],
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_task(id: &str, title: &str) -> Value {
        serde_json::json!({
            "id": id,
            "title": title,
            "status": "planned",
            "dependencies": [],
        })
    }

    #[test]
    fn stub_mode_no_keys_returns_ok_none() {
        // Both keys absent → stub mode → Ok(None).
        let old_ant = std::env::var("ANTHROPIC_API_KEY").ok();
        let old_oai = std::env::var("OPENAI_API_KEY").ok();
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("OPENAI_API_KEY");

        let planner = AnyPlanner::new_from_env(300);
        assert_eq!(planner.active_planners(), vec![PlannerKind::Stub]);

        let goals: Vec<Value> = vec![];
        let metrics = serde_json::json!({});
        let result = planner.maybe_plan(&goals, &metrics, "", "general");
        assert!(matches!(result, Ok(None)));

        // Restore
        if let Some(v) = old_ant {
            std::env::set_var("ANTHROPIC_API_KEY", v);
        }
        if let Some(v) = old_oai {
            std::env::set_var("OPENAI_API_KEY", v);
        }
    }

    #[test]
    fn compound_merge_deduplicates_by_title() {
        let plan_a = Value::Array(vec![
            make_task("t1", "Improve caching"),
            make_task("t2", "Add metrics"),
        ]);
        let plan_b = Value::Array(vec![
            make_task("t3", "Improve caching"), // duplicate title
            make_task("t4", "Reduce latency"),
        ]);

        let merged = merge_plans(plan_a, plan_b);
        let arr = merged.as_array().unwrap();
        assert_eq!(arr.len(), 3, "dedup should remove one duplicate");

        let titles: Vec<&str> = arr
            .iter()
            .filter_map(|t| t.get("title")?.as_str())
            .collect();
        assert!(titles.contains(&"Improve caching"));
        assert!(titles.contains(&"Add metrics"));
        assert!(titles.contains(&"Reduce latency"));
    }

    #[test]
    fn compound_merge_empty_titles_all_included() {
        // Tasks without titles are never deduped.
        let plan_a = Value::Array(vec![
            serde_json::json!({"id":"t1","status":"planned","dependencies":[]}),
        ]);
        let plan_b = Value::Array(vec![
            serde_json::json!({"id":"t2","status":"planned","dependencies":[]}),
        ]);
        let merged = merge_plans(plan_a, plan_b);
        assert_eq!(merged.as_array().unwrap().len(), 2);
    }

    #[test]
    fn active_planners_stub_when_no_providers() {
        let planner = AnyPlanner {
            claude: None,
            codex: None,
        };
        assert_eq!(planner.active_planners(), vec![PlannerKind::Stub]);
    }

    #[test]
    fn extract_tasks_from_array() {
        let arr = Value::Array(vec![make_task("t1", "Task 1")]);
        let tasks = extract_tasks(arr);
        assert_eq!(tasks.len(), 1);
    }

    #[test]
    fn extract_tasks_from_object_with_tasks_key() {
        let obj = serde_json::json!({
            "tasks": [make_task("t1", "Task 1"), make_task("t2", "Task 2")]
        });
        let tasks = extract_tasks(obj);
        assert_eq!(tasks.len(), 2);
    }
}
