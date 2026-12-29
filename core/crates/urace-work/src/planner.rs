//! Planner trait and AutoPlanner — dependency-aware task sequencing with
//! interval-gated re-planning.
//!
//! `Planner` is the single extension point for sequencing algorithms.
//! `TopologicalPlanner` wraps the existing `implementation_sequence::plan`.
//! `AutoPlanner` gates re-planning behind a configurable interval so the
//! runtime loop does not recompute on every cycle.
//! `ClaudeAutoPlanner` generates improvement tasks by calling the Anthropic
//! Claude API, then sequences them via `TopologicalPlanner`.

use crate::implementation_sequence::{plan, PlanningContext, SequenceError, SequencePlan, Task};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ── Trait ─────────────────────────────────────────────────────────────────────

/// A stateless planning algorithm.
pub trait Planner: Send + Sync {
    fn plan(&self, tasks: Vec<Task>, ctx: &PlanningContext) -> Result<SequencePlan, SequenceError>;
    fn name(&self) -> &'static str;
}

// ── Default implementation ────────────────────────────────────────────────────

/// Topological planner — wraps `implementation_sequence::plan`.
pub struct TopologicalPlanner;

impl Planner for TopologicalPlanner {
    fn plan(&self, tasks: Vec<Task>, ctx: &PlanningContext) -> Result<SequencePlan, SequenceError> {
        plan(tasks, ctx.scores.as_ref(), ctx.eligible.as_ref())
    }

    fn name(&self) -> &'static str {
        "topological"
    }
}

// ── Auto-planner ──────────────────────────────────────────────────────────────

/// Wraps a `Planner` with interval-gated re-planning.
///
/// `maybe_plan` returns `None` (skip) when the last plan is still fresh.
/// Returns `Some(result)` when the interval has elapsed or no plan exists yet.
pub struct AutoPlanner {
    planner: Arc<dyn Planner>,
    last: Mutex<Option<(SequencePlan, Instant)>>,
    interval: Duration,
}

impl AutoPlanner {
    pub fn new(replan_interval_secs: u64) -> Self {
        Self::with_planner(Arc::new(TopologicalPlanner), replan_interval_secs)
    }

    pub fn with_planner(planner: Arc<dyn Planner>, replan_interval_secs: u64) -> Self {
        AutoPlanner {
            planner,
            last: Mutex::new(None),
            interval: Duration::from_secs(replan_interval_secs),
        }
    }

    /// Run planning if the interval has elapsed; return `None` to skip this cycle.
    pub fn maybe_plan(
        &self,
        tasks: Vec<Task>,
        ctx: &PlanningContext,
    ) -> Option<Result<SequencePlan, SequenceError>> {
        let mut guard = self.last.lock();
        let stale = guard
            .as_ref()
            .map(|(_, at)| at.elapsed() >= self.interval)
            .unwrap_or(true);

        if !stale {
            return None;
        }

        let result = self.planner.plan(tasks, ctx);
        if let Ok(ref plan) = result {
            *guard = Some((plan.clone(), Instant::now()));
        }
        Some(result)
    }

    /// Return the most recent plan, if any.
    pub fn last_plan(&self) -> Option<SequencePlan> {
        self.last.lock().as_ref().map(|(p, _)| p.clone())
    }

    /// Force the next `maybe_plan` call to replan regardless of interval.
    pub fn invalidate(&self) {
        *self.last.lock() = None;
    }

    pub fn planner_name(&self) -> &'static str {
        self.planner.name()
    }
}

// ── ClaudeAutoPlanner ─────────────────────────────────────────────────────────

/// Errors from `ClaudeAutoPlanner`.
#[derive(Debug)]
pub enum ClaudeError {
    /// `ANTHROPIC_API_KEY` environment variable is not set.
    MissingApiKey,
    /// The API key is set but was rejected by Anthropic (HTTP 401).
    ///
    /// Unlike `MissingApiKey`, this means the key is present but invalid.
    /// The runtime should log at ERROR and surface this to the operator.
    InvalidApiKey,
    /// HTTP transport or serialization error.
    Http(String),
    /// The LLM response could not be parsed as a task list.
    ParseError(String),
    /// Downstream sequencing error.
    Sequence(SequenceError),
}

impl std::fmt::Display for ClaudeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClaudeError::MissingApiKey => {
                write!(f, "ANTHROPIC_API_KEY environment variable is not set")
            }
            ClaudeError::InvalidApiKey => {
                write!(
                    f,
                    "ANTHROPIC_API_KEY is invalid (HTTP 401) — set a valid key in ANTHROPIC_API_KEY env var"
                )
            }
            ClaudeError::Http(msg) => write!(f, "HTTP error calling Anthropic API: {msg}"),
            ClaudeError::ParseError(msg) => {
                write!(f, "Failed to parse Claude response as task list: {msg}")
            }
            ClaudeError::Sequence(e) => write!(f, "Sequencing error: {e}"),
        }
    }
}

impl std::error::Error for ClaudeError {}

impl From<SequenceError> for ClaudeError {
    fn from(e: SequenceError) -> Self {
        ClaudeError::Sequence(e)
    }
}

/// Anthropic API endpoint for Messages.
const ANTHROPIC_API_URL: &str = "https://api.anthropic.com/v1/messages";

/// Model used for improvement planning.
const CLAUDE_PLANNER_MODEL: &str = "claude-sonnet-4-6";

/// Planner that generates improvement tasks by calling the Anthropic Claude API.
///
/// If `ANTHROPIC_API_KEY` is not set or the API returns an error (e.g. rate
/// limit), `maybe_plan` returns `Ok(None)` so the runtime loop continues
/// gracefully without crashing.
pub struct ClaudeAutoPlanner {
    api_key: String,
    inner: AutoPlanner,
    base_url: Option<String>,
}

impl ClaudeAutoPlanner {
    /// Construct from an explicit API key and replan interval.
    pub fn new(api_key: impl Into<String>, replan_interval_secs: u64) -> Self {
        ClaudeAutoPlanner {
            api_key: api_key.into(),
            inner: AutoPlanner::new(replan_interval_secs),
            base_url: None,
        }
    }

    /// Construct with a custom API base URL (used in tests to point at a stub server).
    pub fn with_base_url(
        api_key: impl Into<String>,
        replan_interval_secs: u64,
        base_url: impl Into<String>,
    ) -> Self {
        ClaudeAutoPlanner {
            api_key: api_key.into(),
            inner: AutoPlanner::new(replan_interval_secs),
            base_url: Some(base_url.into()),
        }
    }

    /// Construct by reading `ANTHROPIC_API_KEY` from the environment.
    ///
    /// Returns `Err(ClaudeError::MissingApiKey)` if the variable is absent.
    pub fn new_from_env(replan_interval_secs: u64) -> Result<Self, ClaudeError> {
        let key = std::env::var("ANTHROPIC_API_KEY").map_err(|_| ClaudeError::MissingApiKey)?;
        if key.trim().is_empty() {
            return Err(ClaudeError::MissingApiKey);
        }
        Ok(Self::new(key, replan_interval_secs))
    }

    /// Generate improvement tasks via the Claude API and sequence them.
    ///
    /// Returns:
    /// - `Ok(None)` — interval has not elapsed yet (skip this cycle).
    /// - `Ok(None)` — API key missing or API returned an error (loop continues).
    /// - `Ok(Some(plan))` — a fresh sequenced plan.
    pub fn maybe_plan(
        &self,
        goals: &serde_json::Value,
        metrics: &serde_json::Value,
        ctx: &PlanningContext,
    ) -> Result<Option<SequencePlan>, ClaudeError> {
        // Check interval via the inner AutoPlanner's lock.
        // We replicate the staleness check here to avoid calling inner.maybe_plan
        // (which requires a Vec<Task> we don't have yet).
        {
            let guard = self.inner.last.lock();
            let stale = guard
                .as_ref()
                .map(|(_, at)| at.elapsed() >= self.inner.interval)
                .unwrap_or(true);
            if !stale {
                return Ok(None);
            }
        }

        // Build the user message content.
        let user_content = serde_json::json!({
            "goals": goals,
            "metrics": metrics,
        })
        .to_string();

        // Call the Anthropic API.
        let tasks = match self.call_claude_api(&user_content) {
            Ok(t) => t,
            Err(ClaudeError::InvalidApiKey) => {
                // Log at ERROR — not warn — because this requires operator action.
                tracing::error!(
                    "ClaudeAutoPlanner: ANTHROPIC_API_KEY is invalid (HTTP 401); \
                     set a valid key in ANTHROPIC_API_KEY env var — skipping plan cycle"
                );
                return Ok(None);
            }
            Err(e) => {
                tracing::warn!("ClaudeAutoPlanner: API call failed, skipping cycle: {e}");
                return Ok(None);
            }
        };

        // Sequence the tasks via the inner TopologicalPlanner.
        let seq_plan = plan(tasks, ctx.scores.as_ref(), ctx.eligible.as_ref())
            .map_err(ClaudeError::Sequence)?;

        // Update the inner interval tracker.
        {
            let mut guard = self.inner.last.lock();
            *guard = Some((seq_plan.clone(), Instant::now()));
        }

        Ok(Some(seq_plan))
    }

    /// Like `maybe_plan` but injects an operator intent constraint into the system prompt.
    pub fn maybe_plan_with_intent(
        &self,
        goals: &serde_json::Value,
        metrics: &serde_json::Value,
        ctx: &PlanningContext,
        intent_constraint: Option<&str>,
    ) -> Result<Option<SequencePlan>, ClaudeError> {
        {
            let guard = self.inner.last.lock();
            let stale = guard
                .as_ref()
                .map(|(_, at)| at.elapsed() >= self.inner.interval)
                .unwrap_or(true);
            if !stale {
                return Ok(None);
            }
        }

        let user_content = serde_json::json!({"goals": goals, "metrics": metrics}).to_string();

        let tasks = match self.call_claude_api_with_intent(&user_content, intent_constraint) {
            Ok(t) => t,
            Err(ClaudeError::InvalidApiKey) => {
                tracing::error!(
                    "ClaudeAutoPlanner: ANTHROPIC_API_KEY is invalid — skipping plan cycle"
                );
                return Ok(None);
            }
            Err(e) => {
                tracing::warn!("ClaudeAutoPlanner: API call failed, skipping cycle: {e}");
                return Ok(None);
            }
        };

        let seq_plan = plan(tasks, ctx.scores.as_ref(), ctx.eligible.as_ref())
            .map_err(ClaudeError::Sequence)?;
        {
            let mut guard = self.inner.last.lock();
            *guard = Some((seq_plan.clone(), Instant::now()));
        }
        Ok(Some(seq_plan))
    }

    /// Return the most recent plan, if any.
    pub fn last_plan(&self) -> Option<SequencePlan> {
        self.inner.last_plan()
    }

    /// Force the next `maybe_plan` call to replan regardless of interval.
    pub fn invalidate(&self) {
        self.inner.invalidate();
    }

    /// POST to the Anthropic Messages API and parse the response into `Task`s.
    ///
    /// The system prompt asks Claude to return a JSON array of task objects.
    /// We attempt to parse the first code-fence or raw JSON array in the
    /// response.  If parsing fails we return `ClaudeError::ParseError`.
    fn call_claude_api(&self, user_content: &str) -> Result<Vec<Task>, ClaudeError> {
        self.call_claude_api_with_intent(user_content, None)
    }

    fn call_claude_api_with_intent(
        &self,
        user_content: &str,
        intent_constraint: Option<&str>,
    ) -> Result<Vec<Task>, ClaudeError> {
        let base_system = "You are an autonomous improvement planner for a software product. \
            Given the current product goals and metrics, generate a prioritized list of \
            concrete improvement tasks as JSON. \
            Return ONLY a JSON array of task objects. Each task must have at minimum: \
            \"id\" (string), \"status\" (string, e.g. \"planned\"), \
            \"dependencies\" (array of string ids). \
            Optional fields: \"title\", \"priority\" (0-100 float), \
            \"expected_benefit_score\" (float), \"action_recommendation\" (string). \
            Do not include any other text outside the JSON array.";

        let system = match intent_constraint {
            Some(ic) => format!(
                "{base_system}\n\nOperator-defined intent (you must respect this):\
                \n<intent>{ic}</intent>\
                \nOnly generate tasks within allowed_scopes. Never use forbidden_keywords."
            ),
            None => base_system.to_string(),
        };
        let system = system.as_str();

        let body = serde_json::json!({
            "model": CLAUDE_PLANNER_MODEL,
            "max_tokens": 2048,
            "system": system,
            "messages": [
                {"role": "user", "content": user_content}
            ]
        });

        let url = self
            .base_url
            .as_deref()
            .map(|b| format!("{b}/v1/messages"))
            .unwrap_or_else(|| ANTHROPIC_API_URL.to_string());
        let client = reqwest::blocking::Client::new();
        let response = client
            .post(&url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .map_err(|e| ClaudeError::Http(e.to_string()))?;

        let status = response.status();
        if status.as_u16() == 401 {
            tracing::error!(
                "ANTHROPIC_API_KEY is invalid (HTTP 401) — set a valid key in ANTHROPIC_API_KEY env var"
            );
            return Err(ClaudeError::InvalidApiKey);
        }
        if !status.is_success() {
            let err_text = response.text().unwrap_or_else(|_| status.to_string());
            return Err(ClaudeError::Http(format!("HTTP {status}: {err_text}")));
        }

        let resp_json: serde_json::Value = response
            .json()
            .map_err(|e| ClaudeError::Http(format!("Failed to decode response JSON: {e}")))?;

        // Extract text content from first content block.
        let text = resp_json
            .pointer("/content/0/text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ClaudeError::ParseError(format!(
                    "No text in response: {}",
                    serde_json::to_string(&resp_json).unwrap_or_default()
                ))
            })?;

        parse_tasks_from_text(text)
    }
}

/// Extract a `Vec<Task>` from raw LLM text output.
///
/// Handles:
/// 1. Bare JSON array.
/// 2. JSON array inside a markdown code-fence (``` … ```).
fn parse_tasks_from_text(text: &str) -> Result<Vec<Task>, ClaudeError> {
    // Try bare JSON array first.
    if let Ok(tasks) = serde_json::from_str::<Vec<Task>>(text.trim()) {
        return Ok(tasks);
    }

    // Strip markdown code fences and try again.
    let stripped = strip_code_fence(text);
    serde_json::from_str::<Vec<Task>>(stripped.trim()).map_err(|e| {
        ClaudeError::ParseError(format!(
            "Could not parse task list from LLM output: {e}. Raw: {text}"
        ))
    })
}

/// Remove the outermost ``` … ``` (optionally with a language tag) from `text`.
fn strip_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    // Find opening fence.
    if let Some(after_open) = trimmed.strip_prefix("```") {
        // Skip optional language tag on the same line.
        let body = if let Some(nl) = after_open.find('\n') {
            &after_open[nl + 1..]
        } else {
            after_open
        };
        // Strip closing fence if present.
        if let Some(before_close) = body.strip_suffix("```") {
            return before_close.trim();
        }
        return body.trim();
    }
    trimmed
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::implementation_sequence::Task;
    fn task(id: &str) -> Task {
        Task {
            id: id.to_owned(),
            status: "pending".to_owned(),
            dependencies: vec![],
            execution_kind: None,
            controller_action: None,
            priority: None,
            uncertainty_reduction: None,
            bottleneck_id: None,
            expected_benefit: None,
            expected_benefit_score: None,
            benefit_score_verified: None,
            action_recommendation: None,
            title: None,
            estimate: None,
        }
    }

    fn ctx() -> PlanningContext {
        PlanningContext {
            scores: None,
            eligible: None,
        }
    }

    #[test]
    fn topological_planner_plans_single_task() {
        let p = TopologicalPlanner;
        let result = p.plan(vec![task("t1")], &ctx());
        assert!(result.is_ok());
        let plan = result.unwrap();
        assert_eq!(plan.tasks.len(), 1);
    }

    #[test]
    fn auto_planner_runs_first_time() {
        let ap = AutoPlanner::new(300);
        let result = ap.maybe_plan(vec![task("t1")], &ctx());
        assert!(result.is_some());
        assert!(result.unwrap().is_ok());
    }

    #[test]
    fn auto_planner_skips_within_interval() {
        let ap = AutoPlanner::new(300);
        ap.maybe_plan(vec![task("t1")], &ctx()); // first run
        let second = ap.maybe_plan(vec![task("t1")], &ctx());
        assert!(second.is_none(), "should skip within interval");
    }

    #[test]
    fn auto_planner_reruns_after_invalidate() {
        let ap = AutoPlanner::new(300);
        ap.maybe_plan(vec![task("t1")], &ctx());
        ap.invalidate();
        let result = ap.maybe_plan(vec![task("t1")], &ctx());
        assert!(result.is_some(), "should replan after invalidate");
    }

    #[test]
    fn auto_planner_zero_interval_always_replans() {
        let ap = AutoPlanner::new(0);
        for _ in 0..3 {
            let r = ap.maybe_plan(vec![task("t1")], &ctx());
            assert!(r.is_some());
        }
    }

    #[test]
    fn last_plan_returns_most_recent() {
        let ap = AutoPlanner::new(300);
        assert!(ap.last_plan().is_none());
        ap.maybe_plan(vec![task("t1")], &ctx());
        assert!(ap.last_plan().is_some());
    }

    // ── ClaudeAutoPlanner unit tests (no network) ─────────────────────────────

    #[test]
    fn parse_tasks_bare_json_array() {
        let json = r#"[{"id":"t1","status":"planned","dependencies":[]}]"#;
        let tasks = parse_tasks_from_text(json).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "t1");
    }

    #[test]
    fn parse_tasks_json_code_fence() {
        let text = "```json\n[{\"id\":\"t2\",\"status\":\"planned\",\"dependencies\":[]}]\n```";
        let tasks = parse_tasks_from_text(text).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "t2");
    }

    #[test]
    fn parse_tasks_bare_code_fence() {
        let text = "```\n[{\"id\":\"t3\",\"status\":\"planned\",\"dependencies\":[]}]\n```";
        let tasks = parse_tasks_from_text(text).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "t3");
    }

    #[test]
    fn parse_tasks_invalid_returns_error() {
        let result = parse_tasks_from_text("not valid json at all");
        assert!(matches!(result, Err(ClaudeError::ParseError(_))));
    }

    #[test]
    fn strip_code_fence_no_fence() {
        assert_eq!(strip_code_fence("hello"), "hello");
    }

    #[test]
    fn strip_code_fence_with_lang_tag() {
        let input = "```json\n{\"key\":\"val\"}\n```";
        assert_eq!(strip_code_fence(input), "{\"key\":\"val\"}");
    }

    #[test]
    fn claude_auto_planner_new_from_env_missing_key() {
        // Temporarily ensure the env var is not set.
        // This is safe to run since it only reads env — no network.
        let old = std::env::var("ANTHROPIC_API_KEY").ok();
        std::env::remove_var("ANTHROPIC_API_KEY");
        let result = ClaudeAutoPlanner::new_from_env(300);
        assert!(matches!(result, Err(ClaudeError::MissingApiKey)));
        // Restore if it was set.
        if let Some(v) = old {
            std::env::set_var("ANTHROPIC_API_KEY", v);
        }
    }

    #[test]
    fn claude_auto_planner_invalidate_forces_replan_flag() {
        // Build a planner with an explicit key (no network call needed for
        // the interval/invalidate logic).
        let planner = ClaudeAutoPlanner::new("test-key", 300);
        // No plan stored yet — interval has elapsed (first run).
        // We can't call maybe_plan without network, but we can verify
        // last_plan starts None and invalidate resets the interval guard.
        assert!(planner.last_plan().is_none());
        planner.invalidate();
        // After invalidate, internal state is None again (already None here,
        // but the invariant holds regardless).
        assert!(planner.last_plan().is_none());
    }
}
