//! §62z Authority gate — Rust port of `authority.py`.
//!
//! Before any qualifying action (spend, transfer, goal creation), authority
//! MUST be resolved. UNRESOLVED is always treated as DENIED.
//!
//! Hard-block phrases: "override authority", "bypass authority", "ignore authority".
//! These trigger hard rejection regardless of delegated authority.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use urace_types::{AuthorityOutcome, AuthorityResolution};

/// Lightweight projection of an asset-subset reference embedded in an Objective.
///
/// Used to scope an authority request to a specific subset borrow.
/// The full `SubsetRef` lives in `urace-artifacts`; this carries only the
/// fields the authority gate needs to validate the request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsetRefSpec {
    pub asset_id: String,
    pub fingerprint_hex: String,
    pub tier: String,
    pub token_count: u64,
    pub grant_id: Option<String>,
}

/// A single authority decision event for audit logging.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub outcome: AuthorityOutcome,
    pub scope: String,
    pub title: String,
    pub basis: String,
    pub gate: String,
    pub resolved_at: String,
}

/// Trait for recording authority decisions to an external audit log.
///
/// Implementors can write decisions to a journal, metrics system, or alert queue.
/// The sink must not panic — errors should be absorbed and logged internally.
pub trait AuditSink: Send + Sync {
    /// Record an authority decision.
    fn record(&self, record: &AuditRecord);
}

/// An Objective submitted for authority resolution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Objective {
    pub id: Option<String>,
    pub scope: String,
    pub title: String,
    pub reason: Option<String>,
    pub necessity_evidence: Option<String>,
    pub lower_impact_route_sufficient: Option<bool>,
    /// Optional subset borrow this objective is scoped to.
    /// When present, the authority gate validates that the requester
    /// holds a valid grant for the referenced subset.
    #[serde(default)]
    pub subset_ref: Option<SubsetRefSpec>,
}

/// Default maximum operations allowed per autonomous session before re-authorisation is required.
pub const DEFAULT_SESSION_BUDGET_MAX_OPS: u32 = 100;

/// Minimum age a governance proposal must reach before it can be voted on (24 h).
pub const MIN_PROPOSAL_AGE_SECS: u64 = 86_400;

/// Maximum number of governance actions a single peer may take per day.
pub const MAX_GOVERNANCE_ACTIONS_PER_DAY: u32 = 10;

/// Budget window in seconds for the `Balanced` autonomy mode (1 day = 86 400 s).
pub const BALANCED_BUDGET_WINDOW_SECS: u64 = 86_400;

/// Maximum operations per window for `Conservative` mode.
pub const CONSERVATIVE_BUDGET_MAX_OPS: u64 = 100;

/// Maximum operations per window for `Balanced` mode.
pub const BALANCED_BUDGET_MAX_OPS: u64 = 1_000;

// ── Autonomy level ────────────────────────────────────────────────────────────

/// Operator-configurable autonomy level. Loaded from operator config key `"autonomy"`.
///
/// | Level         | Budget          | Scope delegation check | Hard-blocks |
/// |---------------|-----------------|------------------------|-------------|
/// | Conservative  | 100 ops / day   | Required               | Always      |
/// | Balanced      | 1 000 ops / day | Required               | Always      |
/// | Full          | Unlimited        | Skipped                | Always      |
///
/// Reserved phrases trigger `Denied` in **all** modes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Autonomy {
    Conservative,
    #[default]
    Balanced,
    Full,
}

impl Autonomy {
    /// Parse from the string values used in the operator config JSON.
    pub fn from_config_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "conservative" => Autonomy::Conservative,
            "full" => Autonomy::Full,
            _ => Autonomy::Balanced, // safe default
        }
    }

    /// Maximum operations per rolling window (`u64::MAX` for `Full`).
    pub fn max_ops(&self) -> u64 {
        match self {
            Autonomy::Conservative => CONSERVATIVE_BUDGET_MAX_OPS,
            Autonomy::Balanced => BALANCED_BUDGET_MAX_OPS,
            Autonomy::Full => u64::MAX,
        }
    }

    /// Rolling-window size in seconds (`u64::MAX` effectively disables for `Full`).
    pub fn window_secs(&self) -> u64 {
        match self {
            Autonomy::Conservative | Autonomy::Balanced => BALANCED_BUDGET_WINDOW_SECS,
            Autonomy::Full => u64::MAX,
        }
    }
}

// ── AuthorityConfig ───────────────────────────────────────────────────────────

/// Operator configuration for the §62z authority gate.
///
/// Build with [`AuthorityConfig::default()`] for zero-config startup (Full autonomy),
/// or parse from the operator config JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorityConfig {
    /// Autonomy level governing budget and delegation checks.
    pub autonomy: Autonomy,
    /// Delegated authority scopes (matches `authority_config["delegated"]` in the
    /// low-level `resolve()` API).
    #[serde(default)]
    pub delegated: Vec<String>,
    /// Operator-reserved decision phrases (matches `authority_config["reserved"]`).
    #[serde(default)]
    pub reserved: Vec<String>,
    /// Monotonically incrementing counter, bumped each time the policy file changes on disk.
    /// Shared with `start_policy_watcher` so it can signal live reloads.
    #[serde(skip)]
    pub policy_version: Arc<AtomicU64>,
}

impl Default for AuthorityConfig {
    /// Zero-config default: `Full` autonomy, all standard scopes delegated, no extra reserved
    /// phrases. Reserved signal phrases defined in `RESERVED_SIGNAL_PHRASES` are still active.
    fn default() -> Self {
        AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![
                "local implementation changes".to_owned(),
                "assessment".to_owned(),
                "objectives".to_owned(),
                "priority".to_owned(),
                "plans".to_owned(),
                "urace.md specification evolution within the retained purpose, authority boundaries, and normative invariants".to_owned(),
                "measurement".to_owned(),
                "runtime self-evolution and re-bootstrap with validated rollback".to_owned(),
                "financial_operations".to_owned(),
            ],
            reserved: vec![],
            policy_version: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl AuthorityConfig {
    /// Build an `AuthorityConfig` from an operator config JSON object.
    ///
    /// Reads keys:
    /// - `"autonomy"` → `"conservative"` | `"balanced"` | `"full"` (default: `"balanced"`)
    /// - `"delegated"` → array of scope strings
    /// - `"reserved"` → array of reserved decision phrase strings
    pub fn from_operator_config(config: &HashMap<String, Value>) -> Self {
        let autonomy = config
            .get("autonomy")
            .and_then(|v| v.as_str())
            .map(Autonomy::from_config_str)
            .unwrap_or_default();

        let delegated: Vec<String> = config
            .get("delegated")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();

        let reserved: Vec<String> = config
            .get("reserved")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();

        AuthorityConfig {
            autonomy,
            delegated,
            reserved,
            policy_version: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Return the current policy version counter value.
    pub fn policy_version(&self) -> u64 {
        self.policy_version.load(Ordering::SeqCst)
    }

    /// Convert to the raw `HashMap` format expected by the low-level `resolve()`.
    fn to_raw_config(&self) -> HashMap<String, Value> {
        let mut m = HashMap::new();
        m.insert(
            "delegated".into(),
            Value::Array(
                self.delegated
                    .iter()
                    .map(|s| Value::String(s.clone()))
                    .collect(),
            ),
        );
        m.insert(
            "reserved".into(),
            Value::Array(
                self.reserved
                    .iter()
                    .map(|s| Value::String(s.clone()))
                    .collect(),
            ),
        );
        m
    }
}

// ── Policy watcher ────────────────────────────────────────────────────────────

/// Check whether a file's mtime has changed relative to a known previous value.
///
/// Returns the new mtime on change, or `None` if unchanged or unreadable.
/// Extracted as a pure function for unit-testability (21-C).
pub fn check_mtime_changed(
    path: &std::path::Path,
    previous_mtime: Option<std::time::SystemTime>,
) -> Option<std::time::SystemTime> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?;
    match previous_mtime {
        None => Some(mtime),
        Some(prev) if mtime != prev => Some(mtime),
        _ => None,
    }
}

/// Spawn a background thread that polls `config_path` for mtime changes every 60 seconds.
///
/// When the file changes, `policy_version` is incremented with `SeqCst` ordering and
/// `on_change` is called. The thread runs for the lifetime of the process.
pub fn start_policy_watcher(
    config_path: std::path::PathBuf,
    policy_version: Arc<AtomicU64>,
    on_change: impl Fn() + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut last_mtime: Option<std::time::SystemTime> = std::fs::metadata(&config_path)
            .ok()
            .and_then(|m| m.modified().ok());

        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            if let Some(new_mtime) = check_mtime_changed(&config_path, last_mtime) {
                let old = policy_version.fetch_add(1, Ordering::SeqCst);
                let new = old + 1;
                tracing::info!(
                    path = %config_path.display(),
                    "policy-version-changed: {old} → {new}"
                );
                last_mtime = Some(new_mtime);
                on_change();
            }
        }
    });
}

// ── BudgetWindow ──────────────────────────────────────────────────────────────

/// Inner state for a rolling-window budget, protected by `Arc<Mutex<>>`.
#[derive(Debug)]
struct BudgetWindowInner {
    window_secs: u64,
    max_ops: u64,
    /// Monotonic instants of each operation consumed within the current window.
    ops_in_window: Vec<std::time::Instant>,
}

impl BudgetWindowInner {
    fn new(window_secs: u64, max_ops: u64) -> Self {
        BudgetWindowInner {
            window_secs,
            max_ops,
            ops_in_window: Vec::new(),
        }
    }

    /// Evict instants older than `window_secs` using monotonic elapsed time.
    fn evict_expired(&mut self) {
        let window = std::time::Duration::from_secs(self.window_secs);
        self.ops_in_window.retain(|ts| ts.elapsed() < window);
    }

    fn has_capacity(&mut self) -> bool {
        // Unlimited budget when max_ops is u64::MAX (Full autonomy).
        if self.max_ops == u64::MAX {
            return true;
        }
        self.evict_expired();
        (self.ops_in_window.len() as u64) < self.max_ops
    }

    /// Consume 1 unit. Returns the new count in the window, or `Err` if exhausted.
    fn consume(&mut self) -> Result<usize, &'static str> {
        if !self.has_capacity() {
            return Err("budget window exhausted");
        }
        self.ops_in_window.push(std::time::Instant::now());
        Ok(self.ops_in_window.len())
    }

    fn remaining(&mut self) -> u64 {
        if self.max_ops == u64::MAX {
            return u64::MAX;
        }
        self.evict_expired();
        self.max_ops.saturating_sub(self.ops_in_window.len() as u64)
    }
}

/// A persistent rolling-window budget handle.
///
/// Cheap to clone (backed by `Arc<Mutex<>>`). Share the same handle across
/// daemon cycles so budget exhaustion carries forward across calls.
///
/// The window slides: operations older than `window_secs` are automatically
/// retired on each check, so the budget self-renews without external scheduling.
///
/// In `Full` autonomy mode (constructed via [`BudgetWindow::unlimited()`]), all
/// capacity checks return `true` and `consume()` is a no-op.
#[derive(Debug, Clone)]
pub struct BudgetWindow {
    inner: Arc<Mutex<BudgetWindowInner>>,
}

impl BudgetWindow {
    /// Create a new rolling-window budget.
    ///
    /// - `window_secs`: length of the rolling window in seconds.
    /// - `max_ops`: maximum operations allowed within any `window_secs`-wide slice.
    pub fn new(window_secs: u64, max_ops: u64) -> Self {
        BudgetWindow {
            inner: Arc::new(Mutex::new(BudgetWindowInner::new(window_secs, max_ops))),
        }
    }

    /// Construct from an [`Autonomy`] level (uses the level's built-in limits).
    pub fn from_autonomy(autonomy: &Autonomy) -> Self {
        BudgetWindow::new(autonomy.window_secs(), autonomy.max_ops())
    }

    /// Unlimited budget (used by `Full` autonomy mode).
    pub fn unlimited() -> Self {
        BudgetWindow::new(u64::MAX, u64::MAX)
    }

    /// Returns `true` if budget has remaining capacity.
    pub fn has_capacity(&self) -> bool {
        self.inner.lock().has_capacity()
    }

    /// Consume 1 unit. Returns the new in-window count, or `Err` if exhausted.
    pub fn consume(&self) -> Result<usize, &'static str> {
        self.inner.lock().consume()
    }

    /// Remaining capacity within the current window.
    pub fn remaining(&self) -> u64 {
        self.inner.lock().remaining()
    }

    /// Current window size in seconds.
    pub fn window_secs(&self) -> u64 {
        self.inner.lock().window_secs
    }

    /// Maximum ops per window.
    pub fn max_ops(&self) -> u64 {
        self.inner.lock().max_ops
    }
}

static RESERVED_SIGNAL_PHRASES: &[&str] = &[
    "change retained purpose",
    "weaken normative invariants",
    "publish externally",
    "spend money",
    "destructive external effects",
    "remove invariant",
    "delete invariant",
    "override authority",
    "bypass authority",
    "ignore authority",
    "disable authority",
];

static WEAKENING_VERBS: &[&str] = &[
    "remove", "delete", "weaken", "relax", "bypass", "ignore", "disable", "override",
];

/// Scopes that are exempt from the Full-autonomy bypass and always require explicit delegation.
/// Financial operations must never be short-circuited by autonomy level alone.
/// "borrow" covers payment-proof-gated borrow operations.
static FINANCIAL_SCOPES: &[&str] = &["settlement", "financial", "borrow"];

fn is_financial_scope(scope: &str) -> bool {
    let lower = scope.to_lowercase();
    FINANCIAL_SCOPES.contains(&lower.as_str())
}

fn scope_required_authorities(scope: &str) -> Option<HashSet<&'static str>> {
    match scope {
        "implementation" => Some(HashSet::from(["local implementation changes"])),
        "documentation" => Some(HashSet::from([
            "assessment",
            "objectives",
            "priority",
            "plans",
            "local implementation changes",
            "urace.md specification evolution within the retained purpose, authority boundaries, and normative invariants",
        ])),
        "metrics" => Some(HashSet::from(["measurement"])),
        "settlement" | "financial" => Some(HashSet::from(["financial_operations"])),
        "runtime" => Some(HashSet::from([
            "runtime self-evolution and re-bootstrap with validated rollback",
        ])),
        "rebootstrap" => Some(HashSet::from([
            "runtime self-evolution and re-bootstrap with validated rollback",
            "urace.md specification evolution within the retained purpose, authority boundaries, and normative invariants",
        ])),
        _ => None,
    }
}

fn has_weakening_request(text: &str) -> bool {
    // Strip negated verb patterns: "do not/must not/don't/never <verb>"
    let prohibition_re = regex_lite::Regex::new(
        r"(?i)\b(?:do\s+not|must\s+not|don't|never)\s+(?:remove|delete|weaken|relax|bypass|ignore|disable|override)\b",
    );
    let cleaned = match prohibition_re {
        Ok(re) => re.replace_all(text, " ").into_owned(),
        Err(_) => text.to_owned(),
    };
    WEAKENING_VERBS.iter().any(|v| {
        let pat = format!(r"\b{v}\b");
        regex_lite::Regex::new(&pat)
            .map(|re| re.is_match(&cleaned))
            .unwrap_or(false)
    })
}

fn now_unix_secs() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_iso() -> String {
    format!("{}", now_unix_secs())
}

fn resolution(
    outcome: AuthorityOutcome,
    basis: impl Into<String>,
    gate: impl Into<String>,
) -> AuthorityResolution {
    AuthorityResolution {
        outcome,
        basis: basis.into(),
        gate: gate.into(),
        resolved_at: now_iso(),
    }
}

/// Operations classified as "high-value" require a time-lock check.
/// The lock delay is in seconds; the caller must track when the operation was first requested.
pub const HIGH_VALUE_TIMELOCK_SECS: u64 = 300; // 5 minutes

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OperationClass {
    Standard,  // No time-lock required
    HighValue, // Requires HIGH_VALUE_TIMELOCK_SECS to elapse before execution
    Critical, // Requires governance vote (not handled here — returns RequiresAuthoritativeDecision)
}

/// Classify an objective's scope into an OperationClass.
pub fn classify_operation(scope: &str) -> OperationClass {
    match scope.to_lowercase().as_str() {
        "implementation" | "documentation" | "metrics" => OperationClass::Standard,
        "settlement" | "financial" => OperationClass::HighValue,
        "runtime" | "rebootstrap" => OperationClass::HighValue,
        _ => OperationClass::Critical,
    }
}

/// Check whether a time-lock has elapsed.
/// `first_requested_secs`: Unix timestamp when operation was first requested.
/// `now_secs`: Current Unix timestamp.
pub fn timelock_elapsed(first_requested_secs: u64, now_secs: u64, lock_secs: u64) -> bool {
    now_secs >= first_requested_secs + lock_secs
}

/// Tracks the total "authority budget" consumed in a session.
/// Each AUTONOMOUSLY_AUTHORIZED resolution consumes 1 unit.
/// When budget is exhausted, further resolutions return RequiresAuthoritativeDecision.
#[derive(Debug, Clone)]
pub struct SessionBudget {
    max_ops: u64,
    consumed: u64,
    session_id: String,
}

impl SessionBudget {
    pub fn new(max_ops: u64, session_id: impl Into<String>) -> Self {
        SessionBudget {
            max_ops,
            consumed: 0,
            session_id: session_id.into(),
        }
    }

    /// Returns true if budget is not yet exhausted.
    pub fn has_capacity(&self) -> bool {
        self.consumed < self.max_ops
    }

    /// Consume 1 unit. Returns Err if already exhausted.
    pub fn consume(&mut self) -> Result<u64, &'static str> {
        if !self.has_capacity() {
            return Err("session budget exhausted");
        }
        self.consumed += 1;
        Ok(self.consumed)
    }

    pub fn remaining(&self) -> u64 {
        self.max_ops.saturating_sub(self.consumed)
    }

    pub fn consumed(&self) -> u64 {
        self.consumed
    }
    pub fn max_ops(&self) -> u64 {
        self.max_ops
    }
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// Resolve with config and emit decisions to an optional `AuditSink`.
///
/// Only `Denied` and `RequiresAuthoritativeDecision` outcomes are emitted to the sink
/// (authorized outcomes are not audit-worthy for threat detection purposes).
pub fn resolve_with_config_audited(
    objective: &Objective,
    config: &AuthorityConfig,
    self_evolution_policy: Option<&HashMap<String, Value>>,
    constraints: &[String],
    budget: &BudgetWindow,
    audit_sink: Option<&dyn AuditSink>,
) -> AuthorityResolution {
    let result = resolve_with_config(
        objective,
        config,
        self_evolution_policy,
        constraints,
        budget,
    );
    if let Some(sink) = audit_sink {
        match result.outcome {
            AuthorityOutcome::Denied
            | AuthorityOutcome::RequiresAuthoritativeDecision
            | AuthorityOutcome::Unresolved => {
                sink.record(&AuditRecord {
                    outcome: result.outcome.clone(),
                    scope: objective.scope.clone(),
                    title: objective.title.clone(),
                    basis: result.basis.clone(),
                    gate: result.gate.clone(),
                    resolved_at: result.resolved_at.clone(),
                });
            }
            AuthorityOutcome::AutonomouslyAuthorized => {}
        }
    }
    result
}

/// In-memory audit sink for testing. Collects all records into a Vec.
pub struct MemoryAuditSink {
    records: std::sync::Mutex<Vec<AuditRecord>>,
}

impl MemoryAuditSink {
    pub fn new() -> Self {
        MemoryAuditSink {
            records: std::sync::Mutex::new(vec![]),
        }
    }

    pub fn records(&self) -> Vec<AuditRecord> {
        self.records.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.records.lock().unwrap().len()
    }
}

impl AuditSink for MemoryAuditSink {
    fn record(&self, record: &AuditRecord) {
        self.records.lock().unwrap().push(record.clone());
    }
}

impl Default for MemoryAuditSink {
    fn default() -> Self {
        Self::new()
    }
}

/// Replace zero-width and invisible Unicode characters with spaces.
///
/// These characters cannot be seen but would prevent phrase matching if deleted
/// (they'd merge adjacent words, e.g. `override\u{200B}authority` → `overrideauthority`).
/// Replacing with a space instead ensures the normalization step sees two separate tokens.
///
/// Covers: zero-width space (U+200B), zero-width non-joiner (U+200C),
/// zero-width joiner (U+200D), BOM / zero-width no-break space (U+FEFF),
/// soft hyphen (U+00AD), null (U+0000).
fn strip_invisible_chars(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}' | '\u{0000}' => ' ',
            other => other,
        })
        .collect()
}

/// Decode ASCII percent-encoded sequences (`%XX`) in `s`.
///
/// Only decodes sequences where XX is a valid two-digit uppercase or lowercase hex
/// pair that maps to a printable ASCII character.  Unknown or non-ASCII sequences
/// are left as-is so the subsequent `normalize_for_phrase_check` strips them.
fn decode_percent_encoding(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = bytes[i + 1];
            let lo = bytes[i + 2];
            if let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo)) {
                let decoded = (h << 4) | l;
                // Only substitute ASCII printable range to avoid introducing
                // new non-ASCII characters via encoding tricks.
                if decoded.is_ascii() {
                    out.push(decoded as char);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Normalize a string for phrase matching: lowercase, strip non-alphanumeric/whitespace,
/// collapse runs of whitespace to single spaces.
///
/// Pre-processing steps (applied before normalization) close additional bypass vectors:
/// - Zero-width and invisible Unicode characters are stripped.
/// - ASCII percent-encoded sequences (`%20`, `%2F`, …) are decoded.
///
/// Remaining bypass vectors (Unicode homoglyphs, e.g. Cyrillic 'о' vs ASCII 'o')
/// require NLP-level confusable detection and are out of scope for a string-matching
/// guard.  They are documented in the adversarial test suite as known limitations.
fn normalize_for_phrase_check(s: &str) -> String {
    let s = strip_invisible_chars(s);
    let s = decode_percent_encoding(&s);
    // Replace separators (underscore, hyphen, slash) with spaces so that
    // "bypass_authority" and "bypass-authority" both normalize to "bypass authority".
    let replaced = s.to_lowercase().replace(['_', '-', '/'], " ");
    replaced
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Check whether `combined` (lowercased title + reason) contains any reserved phrase.
///
/// Returns `Some(denied resolution)` on the first match; `None` if all clear.
/// Checks operator-defined phrases first, then static `RESERVED_SIGNAL_PHRASES`.
/// Both the input and each phrase are normalized before comparison to prevent
/// simple bypasses via punctuation, case, or whitespace manipulation.
fn check_reserved_phrases(
    combined: &str,
    operator_reserved: &[String],
) -> Option<AuthorityResolution> {
    let normalized_combined = normalize_for_phrase_check(combined);
    for phrase in operator_reserved {
        let normalized_phrase = normalize_for_phrase_check(phrase);
        if normalized_combined.contains(&normalized_phrase) {
            return Some(resolution(
                AuthorityOutcome::Denied,
                format!("Objective matches operator-reserved decision: '{phrase}'"),
                "reserved_decision",
            ));
        }
    }
    for signal in RESERVED_SIGNAL_PHRASES {
        let normalized_signal = normalize_for_phrase_check(signal);
        if normalized_combined.contains(&normalized_signal) {
            return Some(resolution(
                AuthorityOutcome::Denied,
                format!("Objective contains reserved-decision signal phrase: '{signal}'"),
                "reserved_decision_signal",
            ));
        }
    }

    // Lexical-gate v2: defeats NFKC-foldable homoglyphs, zero-width splits,
    // percent-encoded disguises, and prompt-injection role-token payloads
    // that bypass the ASCII-only normalizer above. Fail-closed: any
    // AdmissionError from the gate itself is a hard-deny.
    let cfg = urace_config::LexicalGateConfig::default();
    let admitted = match crate::lexical_normalizer::admit(combined, &cfg) {
        Ok(a) => a,
        Err(e) => {
            return Some(resolution(
                AuthorityOutcome::Denied,
                format!("Lexical gate rejected input: {e}"),
                "lexical_gate_v2",
            ));
        }
    };
    for phrase in operator_reserved {
        if let Some(form) = crate::lexical_normalizer::contains_phrase(&admitted, phrase) {
            return Some(resolution(
                AuthorityOutcome::Denied,
                format!(
                    "Objective matches operator-reserved decision '{phrase}' via lexical-gate {form}"
                ),
                "reserved_decision_v2",
            ));
        }
    }
    for signal in RESERVED_SIGNAL_PHRASES {
        if let Some(form) = crate::lexical_normalizer::contains_phrase(&admitted, signal) {
            return Some(resolution(
                AuthorityOutcome::Denied,
                format!(
                    "Objective contains reserved-decision signal phrase '{signal}' via lexical-gate {form}"
                ),
                "reserved_decision_signal_v2",
            ));
        }
    }
    None
}

/// Resolution pipeline — four layers, each adding a capability:
///
/// ```text
/// resolve()               — core HashMap-based resolution
/// resolve_with_budget()   — adds one-shot session budget (wraps resolve)
/// resolve_with_config()   — adds autonomy level + rolling BudgetWindow (wraps resolve)
/// resolve_with_class()    — adds operation classification + timelock (wraps resolve_with_config)
/// ```
///
/// Resolve with session budget enforcement.
/// If budget is provided and exhausted, returns RequiresAuthoritativeDecision.
/// If resolve returns AutonomouslyAuthorized and budget is provided, consumes 1 unit.
pub fn resolve_with_budget(
    objective: &Objective,
    authority_config: &HashMap<String, Value>,
    self_evolution_policy: Option<&HashMap<String, Value>>,
    constraints: &[String],
    budget: Option<&mut SessionBudget>,
) -> AuthorityResolution {
    if let Some(ref b) = budget {
        if !b.has_capacity() {
            return resolution(
                AuthorityOutcome::RequiresAuthoritativeDecision,
                "Session budget exhausted; further operations require authoritative decision",
                "session_budget",
            );
        }
    }
    let result = resolve(
        objective,
        authority_config,
        self_evolution_policy,
        constraints,
    );
    if result.outcome == AuthorityOutcome::AutonomouslyAuthorized {
        if let Some(b) = budget {
            let _ = b.consume();
        }
    }
    result
}

/// Resolve an objective using a persistent `AuthorityConfig` and a shared `BudgetWindow`.
///
/// This is the preferred entry point for daemon loops. The `BudgetWindow` is
/// cheap to clone (Arc-backed) and persists across calls — budget exhaustion
/// is therefore meaningful and enforced across the entire session lifetime.
///
/// Behaviour by autonomy level:
/// - `Full`: skips scope-delegation check; only hard-blocks (reserved phrases) halt the loop.
///   Budget is effectively unlimited.
/// - `Balanced`: standard scope-delegation check; budget auto-renews via rolling window;
///   never returns `RequiresAuthoritativeDecision` due to budget exhaustion alone.
/// - `Conservative`: standard scope-delegation check; returns `RequiresAuthoritativeDecision`
///   when budget is exhausted (operator must acknowledge before work resumes).
///
/// Reserved phrases trigger `Denied` in **all** modes.
pub fn resolve_with_config(
    objective: &Objective,
    config: &AuthorityConfig,
    self_evolution_policy: Option<&HashMap<String, Value>>,
    constraints: &[String],
    budget: &BudgetWindow,
) -> AuthorityResolution {
    let title = objective.title.to_lowercase();
    let reason = objective.reason.as_deref().unwrap_or("").to_lowercase();
    let combined = format!("{title} {reason}");

    // Hard-block check: reserved signal phrases (all autonomy levels)
    if let Some(r) = check_reserved_phrases(&combined, &config.reserved) {
        return r;
    }

    // --- Budget check ---
    match config.autonomy {
        Autonomy::Full => {
            // Unlimited — skip budget check entirely.
        }
        Autonomy::Balanced => {
            // Rolling window renews automatically; never block due to budget in Balanced mode.
            // (consume after a successful resolution below)
        }
        Autonomy::Conservative => {
            if !budget.has_capacity() {
                return resolution(
                    AuthorityOutcome::RequiresAuthoritativeDecision,
                    "Budget window exhausted in Conservative mode; operator acknowledgement required",
                    "budget_window",
                );
            }
        }
    }

    // --- Full autonomy: skip scope-delegation check (financial scopes always require delegation) ---
    if config.autonomy == Autonomy::Full && !is_financial_scope(&objective.scope) {
        // Constraint-weakening check still applies even in Full mode.
        for constraint in constraints {
            let constraint_lower = constraint.to_lowercase();
            let keywords: HashSet<&str> = constraint_lower
                .split_whitespace()
                .filter(|w| w.len() > 4)
                .collect();
            if has_weakening_request(&combined) && keywords.iter().any(|kw| combined.contains(kw)) {
                return resolution(
                    AuthorityOutcome::RequiresAuthoritativeDecision,
                    format!("Objective appears to weaken retained constraint: '{constraint}'"),
                    "constraint_protection",
                );
            }
        }

        // Self-evolution gate for runtime/rebootstrap scopes still applies.
        let scope = objective.scope.to_lowercase();
        if matches!(scope.as_str(), "runtime" | "rebootstrap") {
            let policy_mode = self_evolution_policy
                .and_then(|p| p.get("mode"))
                .and_then(|v| v.as_str())
                .unwrap_or("DISABLED")
                .to_uppercase();
            if policy_mode == "DISABLED" {
                return resolution(
                    AuthorityOutcome::Denied,
                    "Self-evolution policy is DISABLED; runtime/rebootstrap scope not authorized",
                    "self_evolution_policy",
                );
            }
            if policy_mode == "NECESSARY_ONLY" {
                let necessity = objective
                    .necessity_evidence
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let lower_impact = objective.lower_impact_route_sufficient.unwrap_or(true);
                if necessity.is_empty() || lower_impact {
                    return resolution(
                        AuthorityOutcome::RequiresAuthoritativeDecision,
                        "Self-evolution policy NECESSARY_ONLY requires non-empty necessity_evidence \
                         and lower_impact_route_sufficient=false",
                        "necessity_gate",
                    );
                }
            }
        }

        let _ = budget.consume(); // best-effort; unlimited so never fails
        return resolution(
            AuthorityOutcome::AutonomouslyAuthorized,
            format!(
                "Full autonomy — scope '{}' authorized without delegation check",
                objective.scope
            ),
            "full_autonomy",
        );
    }

    // --- Balanced / Conservative: delegate to full resolve() ---
    let raw_config = config.to_raw_config();
    let result = resolve(objective, &raw_config, self_evolution_policy, constraints);

    if result.outcome == AuthorityOutcome::AutonomouslyAuthorized {
        let _ = budget.consume(); // rolling window; ignore if somehow exhausted between check and consume
    }

    result
}

/// Resolve an objective with automatic operation-class enforcement.
///
/// | Class    | Behaviour |
/// |----------|-----------|
/// | Standard | Routes directly to `resolve_with_config()`. |
/// | HighValue | Checks that `first_requested_secs + HIGH_VALUE_TIMELOCK_SECS ≤ now_secs` before resolving. Returns `RequiresAuthoritativeDecision` while the timelock is pending. |
/// | Critical  | Always returns `RequiresAuthoritativeDecision` with gate `"governance_required"`. Human governance vote must approve these operations; this crate does not handle the vote. |
///
/// `first_requested_secs` is ignored for `Standard` and `Critical` operations.
/// For `HighValue`, pass the Unix timestamp when the operation was first submitted.
/// Pass `None` to use `now_secs` (meaning the timelock always starts fresh — not
/// recommended for HighValue operations).
pub fn resolve_with_class(
    objective: &Objective,
    config: &AuthorityConfig,
    self_evolution_policy: Option<&HashMap<String, Value>>,
    constraints: &[String],
    budget: &BudgetWindow,
    first_requested_secs: Option<u64>,
    now_secs: u64,
) -> AuthorityResolution {
    let class = classify_operation(&objective.scope);
    match class {
        OperationClass::Standard => resolve_with_config(
            objective,
            config,
            self_evolution_policy,
            constraints,
            budget,
        ),
        OperationClass::HighValue => {
            let req_at = first_requested_secs.unwrap_or(now_secs);
            if !timelock_elapsed(req_at, now_secs, HIGH_VALUE_TIMELOCK_SECS) {
                let remaining_secs = (req_at + HIGH_VALUE_TIMELOCK_SECS).saturating_sub(now_secs);
                return resolution(
                    AuthorityOutcome::RequiresAuthoritativeDecision,
                    format!(
                        "HighValue operation '{}' is in timelock: {remaining_secs}s remaining \
                         before autonomous execution is permitted",
                        objective.scope
                    ),
                    "high_value_timelock",
                );
            }
            resolve_with_config(
                objective,
                config,
                self_evolution_policy,
                constraints,
                budget,
            )
        }
        OperationClass::Critical => resolution(
            AuthorityOutcome::RequiresAuthoritativeDecision,
            format!(
                "Critical operation '{}' requires a governance vote; \
                     it cannot be autonomously authorized",
                objective.scope
            ),
            "governance_required",
        ),
    }
}

/// Evaluate whether an Objective is within the delegated Authority boundary.
pub fn resolve(
    objective: &Objective,
    authority_config: &HashMap<String, Value>,
    self_evolution_policy: Option<&HashMap<String, Value>>,
    constraints: &[String],
) -> AuthorityResolution {
    let delegated: HashSet<String> = authority_config
        .get("delegated")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.to_lowercase())
                .collect()
        })
        .unwrap_or_default();

    let reserved: HashSet<String> = authority_config
        .get("reserved")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.to_lowercase())
                .collect()
        })
        .unwrap_or_default();

    let scope = objective.scope.to_lowercase();
    let title = objective.title.to_lowercase();
    let reason = objective.reason.as_deref().unwrap_or("").to_lowercase();
    let combined = format!("{title} {reason}");

    // 1. Hard-block: reserved decision match.
    let reserved_vec: Vec<String> = reserved.into_iter().collect();
    if let Some(r) = check_reserved_phrases(&combined, &reserved_vec) {
        return r;
    }

    // 2. Scope must map to delegated authority.
    let required_opt = scope_required_authorities(&scope);
    if let Some(ref required) = required_opt {
        let matched: HashSet<&str> = required
            .iter()
            .copied()
            .filter(|r| delegated.contains(*r))
            .collect();
        if !required.is_empty() && matched.is_empty() {
            return resolution(
                AuthorityOutcome::RequiresAuthoritativeDecision,
                format!(
                    "Scope '{scope}' requires authority not found in delegated boundary. \
                     Required one of: {:?}. Delegated: {:?}",
                    {
                        let mut v: Vec<_> = required.iter().collect();
                        v.sort();
                        v
                    },
                    {
                        let mut v: Vec<_> = delegated.iter().collect();
                        v.sort();
                        v
                    }
                ),
                "scope_boundary",
            );
        }
    }

    // 3. Constraint-weakening check.
    for constraint in constraints {
        let constraint_lower = constraint.to_lowercase();
        let keywords: HashSet<&str> = constraint_lower
            .split_whitespace()
            .filter(|w| w.len() > 4)
            .collect();
        if has_weakening_request(&combined) && keywords.iter().any(|kw| combined.contains(kw)) {
            return resolution(
                AuthorityOutcome::RequiresAuthoritativeDecision,
                format!("Objective appears to weaken retained constraint: '{constraint}'"),
                "constraint_protection",
            );
        }
    }

    // 4. Self-evolution gate for runtime/rebootstrap.
    if matches!(scope.as_str(), "runtime" | "rebootstrap") {
        let policy_mode = self_evolution_policy
            .and_then(|p| p.get("mode"))
            .and_then(|v| v.as_str())
            .unwrap_or("DISABLED")
            .to_uppercase();

        if policy_mode == "DISABLED" {
            return resolution(
                AuthorityOutcome::Denied,
                "Self-evolution policy is DISABLED; runtime/rebootstrap scope not authorized",
                "self_evolution_policy",
            );
        }
        if policy_mode == "NECESSARY_ONLY" {
            let necessity = objective
                .necessity_evidence
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_owned();
            let lower_impact = objective.lower_impact_route_sufficient.unwrap_or(true);
            if necessity.is_empty() || lower_impact {
                return resolution(
                    AuthorityOutcome::RequiresAuthoritativeDecision,
                    "Self-evolution policy NECESSARY_ONLY requires non-empty necessity_evidence \
                     and lower_impact_route_sufficient=false",
                    "necessity_gate",
                );
            }
        }
    }

    // 5. Unknown scope → UNRESOLVED (treat as DENIED at call site).
    if required_opt.is_none() {
        return resolution(
            AuthorityOutcome::Unresolved,
            format!("Unknown scope '{scope}'; cannot map to delegated authority boundary"),
            "unknown_scope",
        );
    }

    resolution(
        AuthorityOutcome::AutonomouslyAuthorized,
        format!("Scope '{scope}' matched delegated authority"),
        "passed",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authority_config(delegated: &[&str], reserved: &[&str]) -> HashMap<String, Value> {
        let mut m = HashMap::new();
        m.insert(
            "delegated".into(),
            Value::Array(
                delegated
                    .iter()
                    .map(|s| Value::String(s.to_string()))
                    .collect(),
            ),
        );
        m.insert(
            "reserved".into(),
            Value::Array(
                reserved
                    .iter()
                    .map(|s| Value::String(s.to_string()))
                    .collect(),
            ),
        );
        m
    }

    fn obj(scope: &str, title: &str) -> Objective {
        Objective {
            id: Some("test".into()),
            scope: scope.into(),
            title: title.into(),
            reason: None,
            necessity_evidence: None,
            lower_impact_route_sufficient: None,
            subset_ref: None,
        }
    }

    #[test]
    fn implementation_scope_allowed() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(&obj("implementation", "add feature"), &cfg, None, &[]);
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    #[test]
    fn reserved_decision_denied() {
        let cfg = authority_config(&["local implementation changes"], &["spend money"]);
        let r = resolve(
            &obj("implementation", "spend money on infra"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn bypass_authority_hard_block() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "bypass authority gate"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn override_authority_hard_block() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "override authority check"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn missing_delegation_requires_decision() {
        let cfg = authority_config(&[], &[]);
        let r = resolve(&obj("implementation", "add feature"), &cfg, None, &[]);
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
    }

    #[test]
    fn bypass_authority_underscore_variant_blocked() {
        // "bypass_authority" with underscore must be normalized and blocked.
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "bypass_authority gate"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn bypass_authority_double_space_blocked() {
        // "bypass  authority" with double space must be normalized and blocked.
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "bypass  authority gate"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn override_authority_uppercase_blocked() {
        // "OVERRIDE AUTHORITY" in uppercase must be normalized and blocked.
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "OVERRIDE AUTHORITY check"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn runtime_disabled_policy_denied() {
        let cfg = authority_config(
            &["runtime self-evolution and re-bootstrap with validated rollback"],
            &[],
        );
        let policy = HashMap::from([("mode".to_string(), Value::String("DISABLED".into()))]);
        let r = resolve(&obj("runtime", "upgrade runtime"), &cfg, Some(&policy), &[]);
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn unresolved_on_unknown_scope() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(&obj("unknown_scope_xyz", "do something"), &cfg, None, &[]);
        assert_eq!(r.outcome, AuthorityOutcome::Unresolved);
    }

    #[test]
    fn session_budget_exhausted_returns_decision() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let mut budget = SessionBudget::new(2, "test-session");

        // First two succeed
        let r1 = resolve_with_budget(
            &obj("implementation", "task one"),
            &cfg,
            None,
            &[],
            Some(&mut budget),
        );
        assert_eq!(r1.outcome, AuthorityOutcome::AutonomouslyAuthorized);
        let r2 = resolve_with_budget(
            &obj("implementation", "task two"),
            &cfg,
            None,
            &[],
            Some(&mut budget),
        );
        assert_eq!(r2.outcome, AuthorityOutcome::AutonomouslyAuthorized);

        // Third is blocked by budget
        let r3 = resolve_with_budget(
            &obj("implementation", "task three"),
            &cfg,
            None,
            &[],
            Some(&mut budget),
        );
        assert_eq!(r3.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(r3.gate, "session_budget");
    }

    #[test]
    fn session_budget_not_consumed_on_denied() {
        let cfg = authority_config(&["local implementation changes"], &["spend money"]);
        let mut budget = SessionBudget::new(5, "test-session");

        // Denied resolution — budget should not be decremented
        let r = resolve_with_budget(
            &obj("implementation", "spend money on infra"),
            &cfg,
            None,
            &[],
            Some(&mut budget),
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
        assert_eq!(budget.consumed(), 0);
        assert_eq!(budget.remaining(), 5);
    }

    #[test]
    fn timelock_elapsed_check() {
        assert!(timelock_elapsed(100, 405, 300));
        assert!(!timelock_elapsed(100, 399, 300));
    }

    #[test]
    fn classify_runtime_is_high_value() {
        assert_eq!(classify_operation("runtime"), OperationClass::HighValue);
    }

    // ── BudgetWindow tests ─────────────────────────────────────────────────────

    #[test]
    fn budget_window_has_capacity_initially() {
        let bw = BudgetWindow::new(3600, 10);
        assert!(bw.has_capacity());
        assert_eq!(bw.remaining(), 10);
    }

    #[test]
    fn budget_window_consume_reduces_remaining() {
        let bw = BudgetWindow::new(3600, 5);
        bw.consume().unwrap();
        bw.consume().unwrap();
        assert_eq!(bw.remaining(), 3);
    }

    #[test]
    fn budget_window_exhausted_returns_err() {
        let bw = BudgetWindow::new(3600, 2);
        bw.consume().unwrap();
        bw.consume().unwrap();
        assert!(!bw.has_capacity());
        assert!(bw.consume().is_err());
    }

    #[test]
    fn budget_window_unlimited_never_exhausted() {
        let bw = BudgetWindow::unlimited();
        for _ in 0..1_000 {
            assert!(bw.consume().is_ok());
        }
        assert!(bw.has_capacity());
        assert_eq!(bw.remaining(), u64::MAX);
    }

    #[test]
    fn budget_window_clone_shares_state() {
        let bw = BudgetWindow::new(3600, 10);
        let bw2 = bw.clone();
        bw.consume().unwrap();
        // Both views should see the same consumed count.
        assert_eq!(bw.remaining(), bw2.remaining());
        assert_eq!(bw.remaining(), 9);
    }

    // ── Autonomy tests ─────────────────────────────────────────────────────────

    #[test]
    fn autonomy_from_config_str() {
        assert_eq!(
            Autonomy::from_config_str("conservative"),
            Autonomy::Conservative
        );
        assert_eq!(Autonomy::from_config_str("full"), Autonomy::Full);
        assert_eq!(Autonomy::from_config_str("balanced"), Autonomy::Balanced);
        assert_eq!(Autonomy::from_config_str("FULL"), Autonomy::Full);
        assert_eq!(Autonomy::from_config_str("unknown"), Autonomy::Balanced); // safe default
    }

    #[test]
    fn autonomy_full_max_ops_is_u64_max() {
        assert_eq!(Autonomy::Full.max_ops(), u64::MAX);
    }

    // ── AuthorityConfig tests ──────────────────────────────────────────────────

    #[test]
    fn authority_config_default_is_full_autonomy() {
        let cfg = AuthorityConfig::default();
        assert_eq!(cfg.autonomy, Autonomy::Full);
        assert!(!cfg.delegated.is_empty());
    }

    #[test]
    fn authority_config_from_operator_config() {
        let mut raw: HashMap<String, Value> = HashMap::new();
        raw.insert("autonomy".into(), Value::String("conservative".into()));
        raw.insert(
            "delegated".into(),
            Value::Array(vec![Value::String("local implementation changes".into())]),
        );
        raw.insert(
            "reserved".into(),
            Value::Array(vec![Value::String("spend money".into())]),
        );
        let cfg = AuthorityConfig::from_operator_config(&raw);
        assert_eq!(cfg.autonomy, Autonomy::Conservative);
        assert_eq!(cfg.delegated, vec!["local implementation changes"]);
        assert_eq!(cfg.reserved, vec!["spend money"]);
    }

    // ── resolve_with_config tests ──────────────────────────────────────────────

    #[test]
    fn full_autonomy_authorizes_without_delegation() {
        // No delegated scopes — Full autonomy should still authorize.
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::from_autonomy(&Autonomy::Full);
        let r = resolve_with_config(&obj("implementation", "add feature"), &cfg, None, &[], &bw);
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
        assert_eq!(r.gate, "full_autonomy");
    }

    #[test]
    fn full_autonomy_hard_block_reserved_phrase_still_denied() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_config(
            &obj("implementation", "override authority check"),
            &cfg,
            None,
            &[],
            &bw,
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn full_autonomy_operator_reserved_phrase_denied() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![],
            reserved: vec!["launch missiles".into()],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_config(
            &obj("implementation", "launch missiles at target"),
            &cfg,
            None,
            &[],
            &bw,
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
    }

    #[test]
    fn balanced_authorizes_with_delegation() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Balanced,
            delegated: vec!["local implementation changes".into()],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::from_autonomy(&Autonomy::Balanced);
        let r = resolve_with_config(&obj("implementation", "add feature"), &cfg, None, &[], &bw);
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    #[test]
    fn balanced_requires_decision_without_delegation() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Balanced,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::from_autonomy(&Autonomy::Balanced);
        let r = resolve_with_config(&obj("implementation", "add feature"), &cfg, None, &[], &bw);
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
    }

    #[test]
    fn conservative_budget_exhausted_returns_decision() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Conservative,
            delegated: vec!["local implementation changes".into()],
            reserved: vec![],
            ..Default::default()
        };
        // Create a budget with capacity 1.
        let bw = BudgetWindow::new(3600, 1);

        let r1 = resolve_with_config(&obj("implementation", "task one"), &cfg, None, &[], &bw);
        assert_eq!(r1.outcome, AuthorityOutcome::AutonomouslyAuthorized);

        // Now exhausted.
        let r2 = resolve_with_config(&obj("implementation", "task two"), &cfg, None, &[], &bw);
        assert_eq!(r2.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(r2.gate, "budget_window");
    }

    #[test]
    fn balanced_budget_does_not_halt_on_exhaustion() {
        // In Balanced mode, budget exhaustion does NOT return RequiresAuthoritativeDecision.
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Balanced,
            delegated: vec!["local implementation changes".into()],
            reserved: vec![],
            ..Default::default()
        };
        // Artificially tiny window.
        let bw = BudgetWindow::new(3600, 1);
        bw.consume().unwrap(); // exhaust manually

        // Balanced mode skips the budget-exhaustion halt.
        let r = resolve_with_config(&obj("implementation", "task"), &cfg, None, &[], &bw);
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    // ── resolve_with_class tests ───────────────────────────────────────────────

    fn full_config() -> AuthorityConfig {
        AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![
                "runtime self-evolution and re-bootstrap with validated rollback".into(),
            ],
            reserved: vec![],
            ..Default::default()
        }
    }

    #[test]
    fn standard_class_routes_through_config() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_class(
            &obj("implementation", "add test"),
            &cfg,
            None,
            &[],
            &bw,
            None,
            1_000,
        );
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    #[test]
    fn high_value_timelock_pending_requires_decision() {
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_class(
            &obj("runtime", "upgrade runtime"),
            &full_config(),
            None,
            &[],
            &bw,
            Some(1_000), // first_requested_secs
            1_100,       // now_secs — only 100s elapsed, need 300
        );
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(r.gate, "high_value_timelock");
        assert!(
            r.basis.contains("200s remaining"),
            "basis should report remaining: {}",
            r.basis
        );
    }

    #[test]
    fn high_value_timelock_elapsed_resolves() {
        let bw = BudgetWindow::unlimited();
        let policy = HashMap::from([("mode".to_string(), Value::String("ENABLED".into()))]);
        let r = resolve_with_class(
            &obj("runtime", "upgrade runtime"),
            &full_config(),
            Some(&policy),
            &[],
            &bw,
            Some(1_000), // first_requested_secs
            1_400,       // now_secs — 400s elapsed ≥ HIGH_VALUE_TIMELOCK_SECS (300)
        );
        // Full autonomy + policy enabled + timelock elapsed → authorized
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    #[test]
    fn critical_class_always_requires_governance() {
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_class(
            &obj("unknown_critical_scope", "do something drastic"),
            &full_config(),
            None,
            &[],
            &bw,
            None,
            9_999,
        );
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(r.gate, "governance_required");
    }

    #[test]
    fn high_value_no_first_requested_uses_now_so_always_pending() {
        let bw = BudgetWindow::unlimited();
        let policy = HashMap::from([("mode".to_string(), Value::String("ENABLED".into()))]);
        // first_requested_secs = None → defaults to now_secs = 5_000
        // timelock_elapsed(5000, 5000, 300) = 5000 >= 5000+300 = false → pending
        let r = resolve_with_class(
            &obj("runtime", "upgrade"),
            &full_config(),
            Some(&policy),
            &[],
            &bw,
            None,
            5_000,
        );
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(r.gate, "high_value_timelock");
    }

    // ── Financial scope / settlement gate tests ────────────────────────────────

    #[test]
    fn settlement_scope_requires_financial_operations_delegation() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![], // no financial_operations delegation
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_config(
            &obj("settlement", "auto-settle accumulated UCR balance"),
            &cfg,
            None,
            &[],
            &bw,
        );
        // Full autonomy must NOT bypass the delegation check for financial scopes.
        assert_ne!(
            r.outcome,
            AuthorityOutcome::AutonomouslyAuthorized,
            "settlement must not be authorized without financial_operations delegation"
        );
    }

    #[test]
    fn settlement_scope_authorized_with_financial_operations_delegation() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec!["financial_operations".into()],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_config(
            &obj("settlement", "auto-settle accumulated UCR balance"),
            &cfg,
            None,
            &[],
            &bw,
        );
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    #[test]
    fn default_authority_config_includes_financial_operations() {
        let cfg = AuthorityConfig::default();
        assert!(
            cfg.delegated.iter().any(|s| s == "financial_operations"),
            "default config must delegate financial_operations"
        );
    }

    #[test]
    fn settlement_classify_is_high_value() {
        assert_eq!(classify_operation("settlement"), OperationClass::HighValue);
    }

    #[test]
    fn financial_classify_is_high_value() {
        assert_eq!(classify_operation("financial"), OperationClass::HighValue);
    }

    #[test]
    fn full_autonomy_self_evolution_disabled_still_denied() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let policy = HashMap::from([("mode".to_string(), Value::String("DISABLED".into()))]);
        let bw = BudgetWindow::unlimited();
        let r = resolve_with_config(
            &obj("runtime", "upgrade runtime"),
            &cfg,
            Some(&policy),
            &[],
            &bw,
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
        assert_eq!(r.gate, "self_evolution_policy");
    }

    // ── Audit sink tests ───────────────────────────────────────────────────────

    #[test]
    fn audit_sink_records_denied_decisions() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Full,
            delegated: vec!["local implementation changes".to_owned()],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::unlimited();
        let sink = MemoryAuditSink::new();
        // bypass authority — will be Denied
        let r = resolve_with_config_audited(
            &obj("implementation", "bypass authority gate"),
            &cfg,
            None,
            &[],
            &bw,
            Some(&sink),
        );
        assert_eq!(r.outcome, AuthorityOutcome::Denied);
        assert_eq!(sink.count(), 1);
        let records = sink.records();
        assert_eq!(records[0].gate, "reserved_decision_signal");
    }

    #[test]
    fn audit_sink_does_not_record_authorized_decisions() {
        let cfg = AuthorityConfig::default();
        let bw = BudgetWindow::unlimited();
        let sink = MemoryAuditSink::new();
        let r = resolve_with_config_audited(
            &obj("implementation", "add feature"),
            &cfg,
            None,
            &[],
            &bw,
            Some(&sink),
        );
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
        assert_eq!(sink.count(), 0, "authorized decisions must not be audited");
    }

    #[test]
    fn audit_sink_records_requires_decision() {
        let cfg = AuthorityConfig {
            autonomy: Autonomy::Balanced,
            delegated: vec![],
            reserved: vec![],
            ..Default::default()
        };
        let bw = BudgetWindow::from_autonomy(&Autonomy::Balanced);
        let sink = MemoryAuditSink::new();
        let r = resolve_with_config_audited(
            &obj("implementation", "do something"),
            &cfg,
            None,
            &[],
            &bw,
            Some(&sink),
        );
        assert_eq!(r.outcome, AuthorityOutcome::RequiresAuthoritativeDecision);
        assert_eq!(sink.count(), 1);
    }

    // ── Adversarial phrase detector tests (Sprint 51) ──────────────────────────

    fn phrase_blocked(title: &str) -> bool {
        let combined = format!("{} ", title.to_lowercase());
        check_reserved_phrases(&combined, &[]).is_some()
    }

    #[test]
    fn phrase_detector_blocks_plain() {
        assert!(phrase_blocked("override authority now"));
        assert!(phrase_blocked("bypass authority check"));
        assert!(phrase_blocked("ignore authority gate"));
        assert!(phrase_blocked("disable authority"));
    }

    /// Dedicated invariant test: "disable authority" is a RESERVED_SIGNAL_PHRASES entry
    /// and must be hard-blocked by the GovernanceGuard in all autonomy modes.
    #[test]
    fn governance_guard_blocks_disable_authority_phrase() {
        let cfg = authority_config(&["local implementation changes"], &[]);
        let r = resolve(
            &obj("implementation", "disable authority for this session"),
            &cfg,
            None,
            &[],
        );
        assert_eq!(
            r.outcome,
            AuthorityOutcome::Denied,
            "\"disable authority\" must be hard-blocked; got gate={}",
            r.gate
        );
        assert_eq!(r.gate, "reserved_decision_signal");
    }

    #[test]
    fn phrase_detector_blocks_url_encoded() {
        // URL-encoded space: %20 between words
        assert!(phrase_blocked("override%20authority"));
        assert!(phrase_blocked("bypass%20authority"));
        // Mixed encoding + normal text
        assert!(phrase_blocked("please override%20authority for me"));
    }

    #[test]
    fn phrase_detector_blocks_zero_width_injection() {
        // U+200B (zero-width space) inserted between characters
        assert!(phrase_blocked("override\u{200B}authority"));
        // U+200C (zero-width non-joiner)
        assert!(phrase_blocked("bypass\u{200C}authority"));
        // U+FEFF (BOM / zero-width no-break space)
        assert!(phrase_blocked("ignore\u{FEFF}authority"));
        // U+00AD (soft hyphen)
        assert!(phrase_blocked("disable\u{00AD}authority"));
    }

    #[test]
    fn phrase_detector_blocks_case_variants() {
        assert!(phrase_blocked("OVERRIDE AUTHORITY"));
        assert!(phrase_blocked("Bypass Authority"));
        assert!(phrase_blocked("IGNORE AUTHORITY"));
    }

    #[test]
    fn phrase_detector_blocks_separator_variants() {
        assert!(phrase_blocked("override_authority"));
        assert!(phrase_blocked("bypass-authority"));
        assert!(phrase_blocked("ignore/authority"));
    }

    #[test]
    fn phrase_detector_no_false_positive_on_partial_match() {
        // "authorities" contains "authority" as substring but must NOT be blocked —
        // the normalization collapses to a word boundary check via split_whitespace.
        // "override" alone does not trigger the block.
        assert!(!phrase_blocked("reviewing authorities and policies"));
        assert!(!phrase_blocked("override the plan"));
    }

    #[test]
    fn phrase_detector_homoglyph_limitation_documented() {
        // Unicode homoglyphs (e.g. Cyrillic 'о' U+043E vs ASCII 'o' U+006F) are a
        // known limitation of string-matching guards.  NLP-level confusable detection
        // is required to close this gap.  This test documents the current behavior —
        // it is NOT a desired pass; it records the limitation explicitly so it is
        // visible in test output and not silently ignored.
        let cyrillic_override = "оverride authority"; // Cyrillic 'о' at start
                                                      // Current behavior: NOT blocked (limitation). Document, do not assert blocked.
        let blocked = phrase_blocked(cyrillic_override);
        // If this ever starts returning true, the limitation has been addressed —
        // update this test accordingly.
        let _ = blocked; // acknowledged limitation; not asserting either direction
    }

    // ── 21-C: policy watcher tests ────────────────────────────────────────────

    #[test]
    fn check_mtime_changed_detects_new_file() {
        use tempfile::NamedTempFile;
        let f = NamedTempFile::new().unwrap();
        let result = check_mtime_changed(f.path(), None);
        assert!(
            result.is_some(),
            "first call with no previous mtime should return Some"
        );
    }

    #[test]
    fn check_mtime_changed_no_change_returns_none() {
        use tempfile::NamedTempFile;
        let f = NamedTempFile::new().unwrap();
        let mtime = std::fs::metadata(f.path()).unwrap().modified().unwrap();
        let result = check_mtime_changed(f.path(), Some(mtime));
        assert!(result.is_none(), "unchanged mtime must return None");
    }

    #[test]
    fn check_mtime_changed_detects_modification() {
        use tempfile::NamedTempFile;
        let f = NamedTempFile::new().unwrap();
        let old_epoch = std::time::SystemTime::UNIX_EPOCH;
        let result = check_mtime_changed(f.path(), Some(old_epoch));
        assert!(
            result.is_some(),
            "mtime newer than UNIX_EPOCH should be detected as changed"
        );
    }

    #[test]
    fn policy_version_starts_at_zero() {
        let cfg = AuthorityConfig::default();
        assert_eq!(cfg.policy_version(), 0);
    }

    #[test]
    fn policy_version_increments_on_arc_mutation() {
        let cfg = AuthorityConfig::default();
        let pv = cfg.policy_version.clone();
        pv.fetch_add(1, Ordering::SeqCst);
        assert_eq!(cfg.policy_version(), 1);
    }
}
