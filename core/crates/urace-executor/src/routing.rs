//! Provider routing — ported from `executor_routing.py`.
//!
//! Selects and ranks executor providers based on capability, priority, and
//! recent performance history.  All public symbols mirror the Python module.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

// ── Supported adapter names ───────────────────────────────────────────────────

/// Canonical set of supported executor adapter identifiers.
pub const SUPPORTED_ADAPTERS: &[&str] = &["codex-cli", "claude-cli", "script", "http", "mcp"];

// ── Unavailability classification ─────────────────────────────────────────────

/// Classified reason a provider is currently unavailable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnavailabilityClass {
    /// Usage/rate limit or quota exhaustion (`PROVIDER_CAPACITY`).
    RateLimit,
    /// Auth/model configuration failure (`EXECUTOR_AUTH_UNAVAILABLE`).
    AuthFailure,
    /// Sandbox / execution environment could not start (`EXECUTION_ENVIRONMENT_UNAVAILABLE`).
    ExecutionEnvironment,
    /// Transient network disconnect (`EXECUTOR_TRANSIENT_NETWORK`).
    NetworkError,
    /// Error detail did not match any known pattern.
    Unknown,
}

/// Markers used to detect rate-limit / quota messages (case-insensitive substring).
const RATE_LIMIT_MARKERS: &[&str] = &[
    "usage limit",
    "rate limit",
    "quota exceeded",
    "too many requests",
    "credits exhausted",
    "hit your limit",
];

/// Markers used to detect auth / model-configuration failures.
const AUTH_FAILURE_MARKERS: &[&str] = &[
    "401",
    "unauthorized",
    "not authenticated",
    "invalid api key",
    "authentication failed",
    "login required",
    "not supported when using codex with a chatgpt account",
    "model is not supported",
];

/// Markers used to detect transient infrastructure disconnects.
const TRANSIENT_NETWORK_MARKERS: &[&str] = &[
    "cf-ray:",
    "stream disconnected",
    "connection reset by peer",
    "upstream connect error",
    "upstream disconnect",
    "502 bad gateway",
    "503 service unavailable",
    "504 gateway timeout",
];

/// Markers used to detect execution-environment / sandbox failures.
const EXECUTION_ENVIRONMENT_FAILURES: &[&str] = &[
    "bwrap: loopback: failed rtm_newaddr: operation not permitted",
    "sandbox could not initialize",
    "workspace sandbox failed before",
    "workspace execution sandbox failed before",
];

/// Classify an error message string into the most specific [`UnavailabilityClass`].
///
/// Order matches the Python precedence: rate-limit → auth → execution-env → network → unknown.
pub fn classify_unavailability(error_msg: &str) -> UnavailabilityClass {
    let lower = error_msg.to_lowercase();
    if RATE_LIMIT_MARKERS.iter().any(|m| lower.contains(m)) {
        return UnavailabilityClass::RateLimit;
    }
    if AUTH_FAILURE_MARKERS.iter().any(|m| lower.contains(m)) {
        return UnavailabilityClass::AuthFailure;
    }
    if EXECUTION_ENVIRONMENT_FAILURES
        .iter()
        .any(|m| lower.contains(m))
    {
        return UnavailabilityClass::ExecutionEnvironment;
    }
    if TRANSIENT_NETWORK_MARKERS.iter().any(|m| lower.contains(m)) {
        return UnavailabilityClass::NetworkError;
    }
    UnavailabilityClass::Unknown
}

// ── Provider definition ───────────────────────────────────────────────────────

/// A fully-resolved provider entry as used by the router.
///
/// Fields match the Python dict keys emitted by `provider_definitions()`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDef {
    /// Unique provider identifier (e.g. `"primary"`, `"env-claude"`).
    pub id: String,
    /// Adapter type — one of [`SUPPORTED_ADAPTERS`].
    pub adapter: String,
    /// CLI command or endpoint (adapter-specific).
    pub command: Option<String>,
    /// Relative overall priority (higher is better).
    pub priority: i64,
    /// Capability names this provider supports.
    pub capabilities: Vec<String>,
    /// Per-capability priority overrides.
    #[serde(default)]
    pub capability_priorities: HashMap<String, i64>,
    /// Maximum context tokens this provider's transport can handle.
    pub transport_ceiling_tokens: Option<u64>,
    /// Maximum task complexity this provider should handle.
    /// `None` means the provider handles all complexity levels.
    /// Set to `Simple` for lightweight local models.
    #[serde(default)]
    pub complexity_cap: Option<TaskComplexity>,
    /// Arbitrary extra config fields forwarded from the JSON config.
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl ProviderDef {
    /// Effective priority for a specific capability.
    fn capability_priority(&self, capability: &str) -> i64 {
        self.capability_priorities
            .get(capability)
            .copied()
            .unwrap_or(self.priority)
    }
}

// ── Task complexity ───────────────────────────────────────────────────────────

/// Complexity classification for an execution task.
///
/// Used to route simple tasks to lightweight local models, reducing cost
/// without sacrificing quality on straightforward requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskComplexity {
    /// One-shot, low-context tasks (lint fix, format, rename).
    Simple,
    /// Multi-step tasks requiring moderate context.
    #[default]
    Medium,
    /// Long-horizon, multi-file, or speculative tasks.
    Complex,
}

impl TaskComplexity {
    /// Classify a task from its code/prompt string using simple heuristics.
    ///
    /// Heuristics (order matters):
    /// 1. Short code (≤ 200 chars) + no newlines → `Simple`
    /// 2. Contains `import`, `class`, `fn `, `def `, `async` → `Complex`
    /// 3. Otherwise → `Medium`
    pub fn from_code(code: &str) -> Self {
        let trimmed = code.trim();
        if trimmed.len() <= 200 && !trimmed.contains('\n') {
            return TaskComplexity::Simple;
        }
        let lower = trimmed.to_lowercase();
        if lower.contains("import ")
            || lower.contains("class ")
            || lower.contains("fn ")
            || lower.contains("def ")
            || lower.contains("async ")
        {
            return TaskComplexity::Complex;
        }
        TaskComplexity::Medium
    }
}

/// A minimal task specification used by [`select_provider`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    /// The capability required for this task (e.g. `"mutation"`, `"evaluation"`).
    pub capability: String,
    /// Context tokens the task will consume — capped at provider ceiling.
    pub context_tokens: Option<u64>,
    /// Optional version constraint expressed by the proposing operator (e.g. `"v2.1"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_hint: Option<String>,
    /// Optional SLA deadline in milliseconds for this task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sla_ms: Option<u64>,
    /// Arbitrary task metadata.
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

// ── Building provider list from config ────────────────────────────────────────

/// Default capability set assigned to providers that omit an explicit list.
const DEFAULT_CAPABILITIES: &[&str] = &[
    "discovery",
    "planning",
    "mutation",
    "evaluation",
    "execution",
];

/// Synthesize zero-config provider entries from well-known environment variables.
fn env_auto_providers() -> Vec<ProviderDef> {
    let mut providers = Vec::new();
    let caps: Vec<String> = DEFAULT_CAPABILITIES.iter().map(|s| s.to_string()).collect();

    if std::env::var("ANTHROPIC_API_KEY").is_ok() {
        providers.push(ProviderDef {
            id: "env-claude".into(),
            adapter: "codex-cli".into(),
            command: Some("claude".into()),
            priority: 90,
            capabilities: caps.clone(),
            capability_priorities: HashMap::new(),
            transport_ceiling_tokens: None,
            complexity_cap: None,
            extra: {
                let mut m = HashMap::new();
                m.insert("_source".into(), Value::String("ANTHROPIC_API_KEY".into()));
                m
            },
        });
    }
    if std::env::var("OPENAI_API_KEY").is_ok() {
        providers.push(ProviderDef {
            id: "env-openai".into(),
            adapter: "codex-cli".into(),
            command: Some("codex".into()),
            priority: 80,
            capabilities: caps,
            capability_priorities: HashMap::new(),
            transport_ceiling_tokens: None,
            complexity_cap: None,
            extra: {
                let mut m = HashMap::new();
                m.insert("_source".into(), Value::String("OPENAI_API_KEY".into()));
                m
            },
        });
    }
    providers
}

/// Parse a JSON object into a [`ProviderDef`], applying defaults.
fn parse_provider(obj: &Value) -> Option<ProviderDef> {
    let map = obj.as_object()?;

    // Skip disabled providers.
    if let Some(enabled) = map.get("enabled") {
        if enabled == &Value::Bool(false) {
            return None;
        }
    }

    let id = map.get("id")?.as_str()?.to_string();
    let adapter = map
        .get("adapter")
        .and_then(Value::as_str)
        .unwrap_or("codex-cli")
        .to_string();
    let command = map
        .get("command")
        .and_then(Value::as_str)
        .map(str::to_string);
    let priority = map.get("priority").and_then(Value::as_i64).unwrap_or(0);

    let capabilities: Vec<String> = match map.get("capabilities") {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => DEFAULT_CAPABILITIES.iter().map(|s| s.to_string()).collect(),
    };

    let capability_priorities: HashMap<String, i64> =
        match map.get("capability_priorities").and_then(Value::as_object) {
            Some(cp) => cp
                .iter()
                .filter_map(|(k, v)| v.as_i64().map(|n| (k.clone(), n)))
                .collect(),
            None => HashMap::new(),
        };

    let transport_ceiling_tokens = map.get("transport_ceiling_tokens").and_then(Value::as_u64);

    // Carry through any remaining keys as `extra`.
    let reserved: HashSet<&str> = [
        "id",
        "adapter",
        "command",
        "priority",
        "capabilities",
        "capability_priorities",
        "enabled",
        "transport_ceiling_tokens",
    ]
    .iter()
    .copied()
    .collect();
    let extra: HashMap<String, Value> = map
        .iter()
        .filter(|(k, _)| !reserved.contains(k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    Some(ProviderDef {
        id,
        adapter,
        command,
        priority,
        capabilities,
        capability_priorities,
        transport_ceiling_tokens,
        complexity_cap: None,
        extra,
    })
}

/// Build a ranked provider list from the executor settings object.
///
/// If `config["providers"]` is absent or empty a single default entry is
/// synthesised (matching the Python fallback), then supplemented with any
/// environment-variable auto-detected providers.
///
/// Providers are sorted by descending priority (capability-specific first,
/// then overall).
pub fn routed_provider_definitions(config: &Value) -> Vec<ProviderDef> {
    let mut providers: Vec<ProviderDef> = match config.get("providers").and_then(Value::as_array) {
        Some(arr) if !arr.is_empty() => arr.iter().filter_map(parse_provider).collect(),
        _ => {
            // Fallback: single primary entry derived from `command` setting.
            let command = config
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("codex")
                .to_string();
            vec![ProviderDef {
                id: "primary".into(),
                adapter: "codex-cli".into(),
                command: Some(command),
                priority: 100,
                capabilities: DEFAULT_CAPABILITIES.iter().map(|s| s.to_string()).collect(),
                capability_priorities: HashMap::new(),
                transport_ceiling_tokens: None,
                complexity_cap: None,
                extra: HashMap::new(),
            }]
        }
    };

    // Supplement with zero-config env-var providers (no duplicate IDs).
    let existing_ids: HashSet<String> = providers.iter().map(|p| p.id.clone()).collect();
    for ep in env_auto_providers() {
        if !existing_ids.contains(&ep.id) {
            providers.push(ep);
        }
    }

    // Sort: highest priority first.
    providers.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
    providers
}

// ── Provider selection ────────────────────────────────────────────────────────

/// Select the best provider for `task` from an ordered slice.
///
/// Rules (in order):
/// 1. Provider must list `task.capability` in its `capabilities`.
/// 2. Among compatible providers, the one with the highest capability-specific
///    priority wins.
/// 3. Transport ceiling: if the provider has `transport_ceiling_tokens` and the
///    task's `context_tokens` exceeds it, the provider is skipped.
///
/// Returns `None` if no compatible provider exists.
pub fn select_provider<'a>(
    providers: &'a [ProviderDef],
    task: &TaskSpec,
) -> Option<&'a ProviderDef> {
    providers
        .iter()
        .filter(|p| p.capabilities.iter().any(|c| c == &task.capability))
        .filter(|p| {
            // Transport ceiling check.
            match (p.transport_ceiling_tokens, task.context_tokens) {
                (Some(ceiling), Some(tokens)) => tokens <= ceiling,
                _ => true,
            }
        })
        .max_by_key(|p| p.capability_priority(&task.capability))
}

// ── Provider-by-value selection ──────────────────────────────────────────────

/// A (provider, model, cost_per_1k) triple for value-based selection.
pub struct ProviderModelEntry {
    pub provider: crate::routing::TaskComplexity, // reused as a placeholder; TODO: use ExecutorProvider
    pub model: &'static str,
    pub cost_per_1k: f64,
}

/// Select the highest-value (provider, model) pair from available options.
///
/// Value = fit_score(model, task_type) / cost_per_1k
///
/// `available` is a slice of `(provider_label, model, cost_per_1k)` triples.
/// Returns `(provider_label, model, provider_competition_savings_pct)` where:
/// - `provider_competition_savings_pct` = 1 - (winner_cost / default_cost) × 100,
///   clamped to [0.0, 100.0].  When the winner costs MORE (but higher fit), returns 0.0.
/// - `default_cost` is the cost of the first entry (implicit "default" provider).
pub fn select_provider_by_value<'a>(
    task_type: &str,
    available: &[(&'a str, &'static str, f64)],
    scorer: &dyn crate::model_selector::FitScorer,
) -> Option<(&'a str, &'static str, f64)> {
    if available.is_empty() {
        return None;
    }

    let default_cost = available[0].2;

    let best = available.iter().filter(|(_, _, cost)| *cost > 0.0).max_by(
        |(_, m_a, cost_a), (_, m_b, cost_b)| {
            let val_a = scorer.fit_score(m_a, task_type) / cost_a;
            let val_b = scorer.fit_score(m_b, task_type) / cost_b;
            val_a
                .partial_cmp(&val_b)
                .unwrap_or(std::cmp::Ordering::Equal)
        },
    )?;

    let winner_cost = best.2;
    // savings_pct is only positive when winner costs LESS than default.
    let savings_pct = if winner_cost < default_cost && default_cost > 0.0 {
        ((1.0 - winner_cost / default_cost) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    Some((best.0, best.1, savings_pct))
}

// ── M51 — Executor rotation enforcement ──────────────────────────────────────

/// Maximum number of consecutive jobs a single executor may run before
/// mandatory rotation (default: 10 jobs).
pub const MAX_CONSECUTIVE_JOBS: u64 = 10;

/// Tracks per-executor job counts for rotation enforcement.
pub struct RotationTracker {
    counts: HashMap<String, u64>,
}

impl RotationTracker {
    pub fn new() -> Self {
        RotationTracker {
            counts: HashMap::new(),
        }
    }

    /// Record a job completed by `executor_id`.
    pub fn record_job(&mut self, executor_id: &str) {
        *self.counts.entry(executor_id.to_owned()).or_insert(0) += 1;
    }

    /// Returns `true` iff `executor_id` has exceeded `MAX_CONSECUTIVE_JOBS`
    /// without rotation, and must be rotated before the next job.
    pub fn rotation_required(&self, executor_id: &str) -> bool {
        self.counts.get(executor_id).copied().unwrap_or(0) >= MAX_CONSECUTIVE_JOBS
    }

    /// Reset the job count for `executor_id` (called after rotation).
    pub fn reset(&mut self, executor_id: &str) {
        self.counts.remove(executor_id);
    }

    pub fn job_count(&self, executor_id: &str) -> u64 {
        self.counts.get(executor_id).copied().unwrap_or(0)
    }
}

impl Default for RotationTracker {
    fn default() -> Self {
        Self::new()
    }
}

// ── M75: Version pinning ──────────────────────────────────────────────────────

/// Return `true` if `executor_version` satisfies the `required_version`
/// constraint.
///
/// Supported constraint prefixes:
/// - `""` (empty) — no constraint; always satisfied.
/// - `">=X.Y.Z"` — executor version must be ≥ X.Y.Z.
/// - `"=X.Y.Z"` — executor version must equal X.Y.Z exactly.
/// - Bare `"X.Y.Z"` (no prefix) — treated as an exact-match constraint.
pub fn version_satisfies(executor_version: &str, required_version: &str) -> bool {
    if required_version.is_empty() {
        return true;
    }
    if let Some(min_ver) = required_version.strip_prefix(">=") {
        return semver_gte(executor_version, min_ver.trim());
    }
    if let Some(exact) = required_version.strip_prefix('=') {
        return executor_version.trim() == exact.trim();
    }
    // Default: exact match.
    executor_version.trim() == required_version.trim()
}

/// Return `true` if semver string `a` is ≥ semver string `b`.
///
/// Parses `"X.Y.Z"` triples; non-numeric parts parse as 0.
fn semver_gte(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let parts: Vec<u64> = s.splitn(3, '.').map(|p| p.parse().unwrap_or(0)).collect();
        (
            parts.first().copied().unwrap_or(0),
            parts.get(1).copied().unwrap_or(0),
            parts.get(2).copied().unwrap_or(0),
        )
    };
    parse(a) >= parse(b)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_provider(id: &str, priority: i64, caps: &[&str]) -> ProviderDef {
        ProviderDef {
            id: id.to_string(),
            adapter: "codex-cli".to_string(),
            command: Some("codex".to_string()),
            priority,
            capabilities: caps.iter().map(|s| s.to_string()).collect(),
            capability_priorities: HashMap::new(),
            transport_ceiling_tokens: None,
            complexity_cap: None,
            extra: HashMap::new(),
        }
    }

    // ── classify_unavailability ───────────────────────────────────────────────

    #[test]
    fn classify_rate_limit() {
        assert_eq!(
            classify_unavailability("Error: usage limit reached"),
            UnavailabilityClass::RateLimit
        );
        assert_eq!(
            classify_unavailability("quota exceeded for today"),
            UnavailabilityClass::RateLimit
        );
    }

    #[test]
    fn classify_auth_failure() {
        assert_eq!(
            classify_unavailability("401 Unauthorized"),
            UnavailabilityClass::AuthFailure
        );
        assert_eq!(
            classify_unavailability("Invalid API key provided"),
            UnavailabilityClass::AuthFailure
        );
    }

    #[test]
    fn classify_execution_env() {
        assert_eq!(
            classify_unavailability("sandbox could not initialize"),
            UnavailabilityClass::ExecutionEnvironment
        );
    }

    #[test]
    fn classify_network_error() {
        assert_eq!(
            classify_unavailability("502 Bad Gateway returned"),
            UnavailabilityClass::NetworkError
        );
        assert_eq!(
            classify_unavailability("stream disconnected mid-response"),
            UnavailabilityClass::NetworkError
        );
    }

    #[test]
    fn classify_unknown() {
        assert_eq!(
            classify_unavailability("something completely unexpected"),
            UnavailabilityClass::Unknown
        );
    }

    #[test]
    fn rate_limit_takes_precedence_over_auth() {
        // A message containing both rate-limit and auth markers → RateLimit wins.
        assert_eq!(
            classify_unavailability("401 rate limit exceeded"),
            UnavailabilityClass::RateLimit
        );
    }

    // ── select_provider ───────────────────────────────────────────────────────

    #[test]
    fn select_highest_priority_compatible() {
        let providers = vec![
            make_provider("low", 50, &["mutation"]),
            make_provider("high", 90, &["mutation"]),
            make_provider("mid", 70, &["mutation"]),
        ];
        let task = TaskSpec {
            capability: "mutation".into(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        };
        let selected = select_provider(&providers, &task).unwrap();
        assert_eq!(selected.id, "high");
    }

    #[test]
    fn select_skips_incompatible_capability() {
        let providers = vec![
            make_provider("only-discovery", 100, &["discovery"]),
            make_provider("mutation-low", 20, &["mutation"]),
        ];
        let task = TaskSpec {
            capability: "mutation".into(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        };
        let selected = select_provider(&providers, &task).unwrap();
        assert_eq!(selected.id, "mutation-low");
    }

    #[test]
    fn select_returns_none_when_no_compatible() {
        let providers = vec![make_provider("only-discovery", 100, &["discovery"])];
        let task = TaskSpec {
            capability: "mutation".into(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        };
        assert!(select_provider(&providers, &task).is_none());
    }

    #[test]
    fn transport_ceiling_respected() {
        let mut provider_small = make_provider("small", 100, &["mutation"]);
        provider_small.transport_ceiling_tokens = Some(1000);
        let mut provider_large = make_provider("large", 50, &["mutation"]);
        provider_large.transport_ceiling_tokens = Some(100_000);

        let providers = vec![provider_small, provider_large];
        let task = TaskSpec {
            capability: "mutation".into(),
            context_tokens: Some(50_000),
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        };
        // `small` has higher priority but ceiling too low; `large` should be chosen.
        let selected = select_provider(&providers, &task).unwrap();
        assert_eq!(selected.id, "large");
    }

    #[test]
    fn transport_ceiling_exact_boundary_allowed() {
        let mut p = make_provider("exact", 100, &["mutation"]);
        p.transport_ceiling_tokens = Some(8192);
        let providers = vec![p];
        let task = TaskSpec {
            capability: "mutation".into(),
            context_tokens: Some(8192),
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        };
        assert!(select_provider(&providers, &task).is_some());
    }

    // ── routed_provider_definitions ──────────────────────────────────────────

    #[test]
    fn routed_fallback_primary_created() {
        let config = json!({});
        let defs = routed_provider_definitions(&config);
        assert!(defs.iter().any(|p| p.id == "primary"));
    }

    #[test]
    fn routed_uses_explicit_providers() {
        let config = json!({
            "providers": [
                {"id": "my-provider", "adapter": "claude-cli", "command": "claude", "priority": 100,
                 "capabilities": ["mutation"]}
            ]
        });
        let defs = routed_provider_definitions(&config);
        assert!(defs.iter().any(|p| p.id == "my-provider"));
        // The fallback "primary" should NOT appear when explicit list provided.
        assert!(!defs.iter().any(|p| p.id == "primary"));
    }

    #[test]
    fn routed_disabled_provider_excluded() {
        let config = json!({
            "providers": [
                {"id": "enabled-one", "adapter": "codex-cli", "priority": 100,
                 "capabilities": ["mutation"]},
                {"id": "disabled-one", "adapter": "codex-cli", "priority": 90,
                 "capabilities": ["mutation"], "enabled": false}
            ]
        });
        let defs = routed_provider_definitions(&config);
        assert!(defs.iter().any(|p| p.id == "enabled-one"));
        assert!(!defs.iter().any(|p| p.id == "disabled-one"));
    }

    // ── M51 rotation tracker tests ────────────────────────────────────────────

    #[test]
    fn rotation_not_required_below_limit() {
        let mut tracker = RotationTracker::new();
        for _ in 0..MAX_CONSECUTIVE_JOBS - 1 {
            tracker.record_job("exec-1");
        }
        assert!(!tracker.rotation_required("exec-1"));
    }

    #[test]
    fn rotation_required_at_limit() {
        let mut tracker = RotationTracker::new();
        for _ in 0..MAX_CONSECUTIVE_JOBS {
            tracker.record_job("exec-1");
        }
        assert!(tracker.rotation_required("exec-1"));
    }

    #[test]
    fn rotation_reset_clears_count() {
        let mut tracker = RotationTracker::new();
        for _ in 0..MAX_CONSECUTIVE_JOBS {
            tracker.record_job("exec-1");
        }
        assert!(tracker.rotation_required("exec-1"));
        tracker.reset("exec-1");
        assert!(!tracker.rotation_required("exec-1"));
        assert_eq!(tracker.job_count("exec-1"), 0);
    }

    // ── M75: version_satisfies ────────────────────────────────────────────────

    #[test]
    fn empty_constraint_always_satisfied() {
        assert!(version_satisfies("1.0.0", ""));
        assert!(version_satisfies("0.0.1", ""));
        assert!(version_satisfies("99.99.99", ""));
    }

    #[test]
    fn exact_version_match() {
        assert!(version_satisfies("1.2.3", "=1.2.3"));
        assert!(version_satisfies("1.2.3", "1.2.3"));
        assert!(!version_satisfies("1.2.4", "=1.2.3"));
        assert!(!version_satisfies("1.2.4", "1.2.3"));
        assert!(!version_satisfies("2.0.0", "=1.2.3"));
    }

    #[test]
    fn gte_satisfied() {
        assert!(version_satisfies("1.2.3", ">=1.2.3")); // equal
        assert!(version_satisfies("1.2.4", ">=1.2.3")); // patch higher
        assert!(version_satisfies("1.3.0", ">=1.2.3")); // minor higher
        assert!(version_satisfies("2.0.0", ">=1.2.3")); // major higher
        assert!(version_satisfies("10.0.0", ">=2.0.0")); // large jump
    }

    #[test]
    fn gte_not_satisfied() {
        assert!(!version_satisfies("1.2.2", ">=1.2.3")); // patch lower
        assert!(!version_satisfies("1.1.9", ">=1.2.0")); // minor lower
        assert!(!version_satisfies("0.9.9", ">=1.0.0")); // major lower
    }

    // ── TaskComplexity ────────────────────────────────────────────────────────

    #[test]
    fn short_single_line_is_simple() {
        assert_eq!(
            TaskComplexity::from_code("fix typo"),
            TaskComplexity::Simple
        );
        assert_eq!(
            TaskComplexity::from_code("return x + 1"),
            TaskComplexity::Simple
        );
    }

    #[test]
    fn code_with_import_is_complex() {
        assert_eq!(
            TaskComplexity::from_code("import os\npath = os.getcwd()"),
            TaskComplexity::Complex
        );
    }

    #[test]
    fn code_with_fn_is_complex() {
        assert_eq!(
            TaskComplexity::from_code("fn main() {\n    println!(\"hi\");\n}"),
            TaskComplexity::Complex
        );
    }

    #[test]
    fn multiline_no_keywords_is_medium() {
        let code = "line1\nline2\nline3\nsome logic here without keywords";
        assert_eq!(TaskComplexity::from_code(code), TaskComplexity::Medium);
    }

    #[test]
    fn default_complexity_is_medium() {
        assert_eq!(TaskComplexity::default(), TaskComplexity::Medium);
    }
}
