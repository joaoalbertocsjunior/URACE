//! Operator-defined intent corpus — bounds what the AI auto-planner may generate.
//!
//! Loaded from `state/intent.json` at startup. When the file is absent the
//! default corpus is fully permissive (all scopes allowed, no forbidden keywords),
//! preserving existing behaviour for deployments that have not opted in.
//!
//! The `revision` field is the SHA-256 hex of the raw file content. It is set
//! by `urace governance set-intent` and stored in `AcceptedProductState.active_intent_revision`
//! so that a mid-run change is detected and planning is suspended until the
//! operator acknowledges via `urace governance set-intent --acknowledge`.

use regex::RegexSet;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

use urace_work::WorkTask;

// ── IntentCorpus ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentCorpus {
    /// SHA-256 hex of the file content when last written by set-intent CLI.
    #[serde(default)]
    pub revision: String,
    /// Scopes the planner is allowed to generate tasks for.
    /// Empty = allow all scopes (default permissive).
    #[serde(default)]
    pub allowed_scopes: Vec<String>,
    /// Scopes the planner is explicitly forbidden from touching.
    #[serde(default)]
    pub forbidden_scopes: Vec<String>,
    /// Task titles must start with one of these prefixes (case-insensitive).
    /// Empty = no prefix constraint.
    #[serde(default)]
    pub allowed_goal_prefixes: Vec<String>,
    /// Any of these substrings in a task title causes rejection.
    #[serde(default)]
    pub forbidden_keywords: Vec<String>,
    /// Maximum number of AI-generated tasks active at once per scope.
    /// 0 = unlimited.
    #[serde(default)]
    pub max_concurrent_ai_goals: usize,
    /// When true, a task whose scope is not in `allowed_scopes` requires human approval.
    #[serde(default)]
    pub require_human_approval_for_new_scope: bool,

    /// Compiled case-insensitive `RegexSet` over `forbidden_keywords`.
    /// Built once at load time; `None` when `forbidden_keywords` is empty.
    /// `#[serde(skip)]` — not persisted, rebuilt from `forbidden_keywords` after load.
    #[serde(skip)]
    keyword_set: Option<RegexSet>,
}

impl Default for IntentCorpus {
    fn default() -> Self {
        IntentCorpus {
            revision: String::new(),
            allowed_scopes: Vec::new(),
            forbidden_scopes: Vec::new(),
            allowed_goal_prefixes: Vec::new(),
            forbidden_keywords: Vec::new(),
            max_concurrent_ai_goals: 0,
            require_human_approval_for_new_scope: false,
            keyword_set: None,
        }
    }
}

// ── IntentViolation ───────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum IntentViolation {
    ForbiddenScope { scope: String },
    ForbiddenKeyword { keyword: String },
    NewScopeRequiresApproval { scope: String },
    ConcurrentGoalCapExceeded { cap: usize },
}

impl std::fmt::Display for IntentViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IntentViolation::ForbiddenScope { scope } =>
                write!(f, "scope '{scope}' is forbidden by intent corpus"),
            IntentViolation::ForbiddenKeyword { keyword } =>
                write!(f, "task title contains forbidden keyword '{keyword}'"),
            IntentViolation::NewScopeRequiresApproval { scope } =>
                write!(f, "scope '{scope}' is not in allowed_scopes and require_human_approval_for_new_scope is set"),
            IntentViolation::ConcurrentGoalCapExceeded { cap } =>
                write!(f, "concurrent AI goal cap of {cap} exceeded"),
        }
    }
}

// ── impl IntentCorpus ─────────────────────────────────────────────────────────

impl IntentCorpus {
    /// Load from `{root}/state/intent.json`; return `Default` when absent.
    pub fn load(root: &Path) -> Self {
        let path = root.join("state").join("intent.json");
        if !path.exists() {
            return Self::default();
        }
        match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<IntentCorpus>(&raw)
                .unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "intent.json parse error — using permissive default");
                    Self::default()
                })
                .with_compiled_keywords(),
            Err(e) => {
                tracing::warn!(error = %e, "intent.json read error — using permissive default");
                Self::default()
            }
        }
    }

    /// Compile `forbidden_keywords` into a `RegexSet` for O(n) matching.
    /// Each keyword is treated as a literal substring (regex-escaped),
    /// matched case-insensitively via the `(?i)` flag.
    fn with_compiled_keywords(mut self) -> Self {
        if !self.forbidden_keywords.is_empty() {
            let patterns: Vec<String> = self
                .forbidden_keywords
                .iter()
                .map(|k| format!("(?i){}", regex::escape(k)))
                .collect();
            self.keyword_set = RegexSet::new(&patterns).ok();
        }
        self
    }

    /// SHA-256 hex of raw file content. Used to detect mid-run intent changes.
    pub fn revision_hash(content: &str) -> String {
        hex::encode(Sha256::digest(content.as_bytes()))
    }

    /// Compute the current revision hash from disk. Returns empty string when absent.
    pub fn current_revision_hash(root: &Path) -> String {
        let path = root.join("state").join("intent.json");
        std::fs::read_to_string(&path)
            .map(|s| Self::revision_hash(&s))
            .unwrap_or_default()
    }

    /// Validate a planner-generated task against the corpus.
    ///
    /// `active_scopes` is the list of scopes currently present in the work market
    /// (used for the concurrent cap check).
    pub fn validate_task(
        &self,
        task: &WorkTask,
        active_scope_counts: &std::collections::HashMap<String, usize>,
    ) -> Result<(), IntentViolation> {
        let scope = task
            .required_capabilities
            .first()
            .map(|s| s.as_str())
            .unwrap_or("general");
        let title = &task.task_id;

        // 1. Forbidden scope check (always enforced regardless of allowed list).
        if self.forbidden_scopes.iter().any(|fs| fs == scope) {
            return Err(IntentViolation::ForbiddenScope {
                scope: scope.to_string(),
            });
        }

        // 2. Allowed scope check (only when list is non-empty).
        if !self.allowed_scopes.is_empty() && !self.allowed_scopes.iter().any(|s| s == scope) {
            if self.require_human_approval_for_new_scope {
                return Err(IntentViolation::NewScopeRequiresApproval {
                    scope: scope.to_string(),
                });
            }
        }

        // 3. Forbidden keyword check (case-insensitive, compiled RegexSet).
        if let Some(set) = &self.keyword_set {
            if let Some(idx) = set.matches(title).into_iter().next() {
                let keyword = self
                    .forbidden_keywords
                    .get(idx)
                    .cloned()
                    .unwrap_or_default();
                return Err(IntentViolation::ForbiddenKeyword { keyword });
            }
        } else if !self.forbidden_keywords.is_empty() {
            // Fallback for corpora built without load() (e.g. unit tests constructing directly).
            let title_lower = title.to_lowercase();
            for kw in &self.forbidden_keywords {
                if title_lower.contains(&kw.to_lowercase()) {
                    return Err(IntentViolation::ForbiddenKeyword {
                        keyword: kw.clone(),
                    });
                }
            }
        }

        // 4. Concurrent goal cap (0 = unlimited).
        if self.max_concurrent_ai_goals > 0 {
            let active = active_scope_counts.get(scope).copied().unwrap_or(0);
            if active >= self.max_concurrent_ai_goals {
                return Err(IntentViolation::ConcurrentGoalCapExceeded {
                    cap: self.max_concurrent_ai_goals,
                });
            }
        }

        Ok(())
    }

    /// Render the corpus as a compact JSON string suitable for injecting into
    /// a Claude system prompt.
    pub fn as_prompt_constraint(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// True when this corpus imposes no restrictions (default permissive).
    pub fn is_permissive(&self) -> bool {
        self.allowed_scopes.is_empty()
            && self.forbidden_scopes.is_empty()
            && self.forbidden_keywords.is_empty()
            && self.max_concurrent_ai_goals == 0
            && !self.require_human_approval_for_new_scope
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn task(scope: &str) -> WorkTask {
        WorkTask {
            task_id: format!("goal-{scope}-test"),
            required_capabilities: vec![scope.to_string()],
            budget_ucr: 0,
            posted_at: "0".to_string(),
            poster_peer_id: "daemon".to_string(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    fn task_with_title(scope: &str, title: &str) -> WorkTask {
        WorkTask {
            task_id: title.to_string(),
            required_capabilities: vec![scope.to_string()],
            budget_ucr: 0,
            posted_at: "0".to_string(),
            poster_peer_id: "daemon".to_string(),
            economy_scope: urace_types::EconomyScope::default(),
        }
    }

    #[test]
    fn default_corpus_is_permissive() {
        let corpus = IntentCorpus::default();
        assert!(corpus.is_permissive());
        let t = task("settlement");
        assert!(corpus.validate_task(&t, &HashMap::new()).is_ok());
    }

    #[test]
    fn forbidden_scope_rejected() {
        let corpus = IntentCorpus {
            forbidden_scopes: vec!["settlement".into()],
            ..Default::default()
        };
        let t = task("settlement");
        assert!(matches!(
            corpus.validate_task(&t, &HashMap::new()),
            Err(IntentViolation::ForbiddenScope { .. })
        ));
    }

    #[test]
    fn allowed_scope_passes() {
        let corpus = IntentCorpus {
            allowed_scopes: vec!["implementation".into()],
            require_human_approval_for_new_scope: true,
            ..Default::default()
        };
        let t = task("implementation");
        assert!(corpus.validate_task(&t, &HashMap::new()).is_ok());
    }

    #[test]
    fn new_scope_requires_approval() {
        let corpus = IntentCorpus {
            allowed_scopes: vec!["implementation".into()],
            require_human_approval_for_new_scope: true,
            ..Default::default()
        };
        let t = task("settlement");
        assert!(matches!(
            corpus.validate_task(&t, &HashMap::new()),
            Err(IntentViolation::NewScopeRequiresApproval { .. })
        ));
    }

    #[test]
    fn forbidden_keyword_rejected() {
        let corpus = IntentCorpus {
            forbidden_keywords: vec!["override authority".into()],
            ..Default::default()
        };
        let t = task_with_title("general", "override authority now");
        assert!(matches!(
            corpus.validate_task(&t, &HashMap::new()),
            Err(IntentViolation::ForbiddenKeyword { .. })
        ));
    }

    #[test]
    fn forbidden_keyword_case_insensitive() {
        let corpus = IntentCorpus {
            forbidden_keywords: vec!["Transfer".into()],
            ..Default::default()
        };
        let t = task_with_title("general", "transfer funds");
        assert!(matches!(
            corpus.validate_task(&t, &HashMap::new()),
            Err(IntentViolation::ForbiddenKeyword { .. })
        ));
    }

    #[test]
    fn concurrent_cap_enforced() {
        let corpus = IntentCorpus {
            max_concurrent_ai_goals: 2,
            ..Default::default()
        };
        let t = task("implementation");
        let mut counts = HashMap::new();
        counts.insert("implementation".to_string(), 2usize);
        assert!(matches!(
            corpus.validate_task(&t, &counts),
            Err(IntentViolation::ConcurrentGoalCapExceeded { cap: 2 })
        ));
        counts.insert("implementation".to_string(), 1usize);
        assert!(corpus.validate_task(&t, &counts).is_ok());
    }

    #[test]
    fn revision_hash_is_deterministic() {
        let h1 = IntentCorpus::revision_hash("hello");
        let h2 = IntentCorpus::revision_hash("hello");
        assert_eq!(h1, h2);
        assert_ne!(h1, IntentCorpus::revision_hash("world"));
    }

    #[test]
    fn load_absent_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let corpus = IntentCorpus::load(dir.path());
        assert!(corpus.is_permissive());
    }

    #[test]
    fn load_valid_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        let content = r#"{"forbidden_scopes":["settlement"]}"#;
        std::fs::write(dir.path().join("state").join("intent.json"), content).unwrap();
        let corpus = IntentCorpus::load(dir.path());
        assert_eq!(corpus.forbidden_scopes, vec!["settlement"]);
    }

    #[cfg(test)]
    mod prop_tests {
        use super::*;
        use proptest::prelude::*;
        use std::collections::HashMap;

        fn task_for(scope: &str, title: &str) -> WorkTask {
            WorkTask {
                task_id: title.to_string(),
                required_capabilities: vec![scope.to_string()],
                budget_ucr: 0,
                posted_at: "0".to_string(),
                poster_peer_id: "daemon".to_string(),
                economy_scope: urace_types::EconomyScope::default(),
            }
        }

        /// Randomly upper/lowercase a string.
        fn arb_mixed_case(s: &str) -> impl Strategy<Value = String> + '_ {
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len();
            proptest::collection::vec(any::<bool>(), n).prop_map(move |flips| {
                chars
                    .iter()
                    .zip(flips.iter())
                    .map(|(c, upper)| {
                        if *upper {
                            c.to_uppercase().next().unwrap_or(*c)
                        } else {
                            c.to_lowercase().next().unwrap_or(*c)
                        }
                    })
                    .collect()
            })
        }

        proptest! {
            /// Invariant: a forbidden keyword embedded anywhere in a title (any
            /// capitalisation) must always be rejected by validate_task.
            #[test]
            fn forbidden_keyword_always_rejected(
                prefix in "[a-z ]{0,10}",
                suffix in "[a-z ]{0,10}",
                flip_bits in proptest::collection::vec(any::<bool>(), 8),
            ) {
                let keyword = "transfer";
                // Build a mixed-case version of the keyword using flip_bits.
                let mixed: String = keyword.chars().zip(flip_bits.iter().cycle()).map(|(c, up)| {
                    if *up { c.to_uppercase().next().unwrap_or(c) } else { c }
                }).collect();
                let title = format!("{prefix}{mixed}{suffix}");
                let corpus = IntentCorpus {
                    forbidden_keywords: vec![keyword.to_string()],
                    ..Default::default()
                };
                // The fallback path (no compiled keyword_set) must also reject.
                let t = task_for("general", &title);
                prop_assert!(
                    matches!(corpus.validate_task(&t, &HashMap::new()), Err(IntentViolation::ForbiddenKeyword { .. })),
                    "title {:?} should be rejected for keyword {:?}", title, keyword
                );
            }

            /// Invariant: permissive corpus never rejects regardless of scope/title.
            #[test]
            fn permissive_corpus_never_rejects(
                scope in "[a-z]{1,12}",
                title in "[a-zA-Z0-9 ]{1,40}",
            ) {
                let corpus = IntentCorpus::default();
                let t = task_for(&scope, &title);
                prop_assert!(corpus.validate_task(&t, &HashMap::new()).is_ok());
            }

            /// Invariant: forbidden scope is always rejected regardless of title.
            #[test]
            fn forbidden_scope_always_rejected(title in "[a-zA-Z0-9 ]{1,40}") {
                let corpus = IntentCorpus {
                    forbidden_scopes: vec!["settlement".to_string()],
                    ..Default::default()
                };
                let t = task_for("settlement", &title);
                let rejected = matches!(
                    corpus.validate_task(&t, &HashMap::new()),
                    Err(IntentViolation::ForbiddenScope { .. })
                );
                prop_assert!(rejected, "settlement scope must be rejected");
            }
        }
    }
}
