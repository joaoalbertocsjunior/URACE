//! H1 — Granular executor configuration UX.
//!
//! Lets operators declare a *roster* of executors instead of a single
//! implicit default. Each entry is a user-named handle onto an adapter
//! (claude-cli, codex-cli, openai, mcp, script, http, …) with per-entry
//! model, timeout override, cost hint and free-form routing tags.
//!
//! The roster is the common surface H2–H7 route against:
//!   - H2 picks main + fallback chain + per-task preferred by `id` / tag.
//!   - H3 generalises `kind` to AI | Api | System | Aggregator.
//!   - H4/H5 extend aggregator + chaining semantics.
//!   - H7 project-onboard writes roster entries.
//!
//! Pure-policy: this module owns the schema and validation. Wiring to the
//! `Executor` trait (and the authoritative adapter list) lives in
//! `urace-executor`; callers reconcile roster entries against that list at
//! boot.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

/// High-level executor class. Pure classification — no runtime behaviour
/// attached here (H3 will grow this). `Ai` is the current default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExecutorKind {
    Ai,
    Api,
    System,
    Aggregator,
}

impl Default for ExecutorKind {
    fn default() -> Self { ExecutorKind::Ai }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutorEntry {
    /// Operator-facing name, e.g. `"claude-main"`. Must be unique in the
    /// roster.
    pub id: String,
    /// Adapter identifier. Must be one of
    /// `urace_executor::routing::SUPPORTED_ADAPTERS` at wire time; this
    /// crate does not re-validate against that list to stay leaf.
    pub adapter: String,
    /// Adapter-specific model name (e.g. `"claude-opus-4-7"`). `None`
    /// means adapter default.
    pub model: Option<String>,
    /// Classification (AI / API / System / Aggregator). Default `Ai`.
    pub kind: ExecutorKind,
    /// `false` keeps the entry in config but excludes it from routing.
    pub enabled: bool,
    /// Free-form routing tags, e.g. `["main", "fast"]`. Deduplicated on
    /// validation.
    pub role_tags: Vec<String>,
    /// Per-entry request timeout override (seconds). `None` falls back to
    /// `ExecutorParams::request_timeout_secs`.
    pub timeout_override_secs: Option<u64>,
    /// Expected cost per typical dispatch in UCR base units. Used by H2
    /// cheaper-of selection and cost accounting.
    pub cost_hint_units: Option<u64>,
    /// Env var to read credentials from, e.g. `"ANTHROPIC_API_KEY"`.
    pub api_key_env: Option<String>,
}

impl Default for ExecutorEntry {
    fn default() -> Self {
        ExecutorEntry {
            id: String::new(),
            adapter: String::new(),
            model: None,
            kind: ExecutorKind::default(),
            enabled: true,
            role_tags: Vec::new(),
            timeout_override_secs: None,
            cost_hint_units: None,
            api_key_env: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutorRosterConfig {
    pub entries: Vec<ExecutorEntry>,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ExecutorRosterError {
    #[error("duplicate executor id `{id}`")]
    DuplicateId { id: String },
    #[error("executor `{id}` has empty adapter")]
    EmptyAdapter { id: String },
    #[error("executor entry has empty id")]
    EmptyId,
    #[error("no enabled executor in roster (need at least one)")]
    NoEnabled,
    #[error("executor `{id}` has timeout override 0 (use None instead)")]
    ZeroTimeout { id: String },
}

impl ExecutorRosterConfig {
    /// Validates the roster: unique ids, non-empty id+adapter, at least one
    /// enabled, no zero timeouts. Returns the validated roster with each
    /// entry's `role_tags` deduplicated and ordered.
    pub fn validate(&self) -> Result<ExecutorRosterConfig, ExecutorRosterError> {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for e in &self.entries {
            if e.id.is_empty() {
                return Err(ExecutorRosterError::EmptyId);
            }
            if e.adapter.is_empty() {
                return Err(ExecutorRosterError::EmptyAdapter { id: e.id.clone() });
            }
            if let Some(0) = e.timeout_override_secs {
                return Err(ExecutorRosterError::ZeroTimeout { id: e.id.clone() });
            }
            if !seen.insert(e.id.as_str()) {
                return Err(ExecutorRosterError::DuplicateId { id: e.id.clone() });
            }
        }
        if !self.entries.is_empty() && !self.entries.iter().any(|e| e.enabled) {
            return Err(ExecutorRosterError::NoEnabled);
        }
        let mut out = self.clone();
        for e in &mut out.entries {
            let mut tags: BTreeSet<String> = e.role_tags.drain(..).collect();
            e.role_tags = tags.iter().cloned().collect();
            tags.clear();
        }
        Ok(out)
    }

    /// First enabled entry carrying `tag` in its `role_tags`. None if no
    /// match.
    pub fn first_by_tag(&self, tag: &str) -> Option<&ExecutorEntry> {
        self.entries
            .iter()
            .find(|e| e.enabled && e.role_tags.iter().any(|t| t == tag))
    }

    /// All enabled entries carrying `tag`.
    pub fn enabled_by_tag(&self, tag: &str) -> Vec<&ExecutorEntry> {
        self.entries
            .iter()
            .filter(|e| e.enabled && e.role_tags.iter().any(|t| t == tag))
            .collect()
    }

    /// Lookup by exact id (ignores `enabled`).
    pub fn find(&self, id: &str) -> Option<&ExecutorEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// All enabled entries in declared order.
    pub fn enabled(&self) -> Vec<&ExecutorEntry> {
        self.entries.iter().filter(|e| e.enabled).collect()
    }

    /// Recommended starter roster: one Claude AI executor tagged `main`.
    /// Caller swaps in their actual API key env var and model as needed.
    pub fn preset_single_claude() -> Self {
        ExecutorRosterConfig {
            entries: vec![ExecutorEntry {
                id: "claude-main".into(),
                adapter: "claude-cli".into(),
                model: Some("claude-opus-4-7".into()),
                kind: ExecutorKind::Ai,
                enabled: true,
                role_tags: vec!["main".into()],
                timeout_override_secs: None,
                cost_hint_units: None,
                api_key_env: Some("ANTHROPIC_API_KEY".into()),
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, adapter: &str, enabled: bool, tags: &[&str]) -> ExecutorEntry {
        ExecutorEntry {
            id: id.into(),
            adapter: adapter.into(),
            enabled,
            role_tags: tags.iter().map(|s| (*s).into()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn h1_default_roster_is_empty_and_ok() {
        let r = ExecutorRosterConfig::default();
        // Empty roster is valid shape; wire-time bootstrap decides whether
        // "empty" means "no executor configured" and fails there.
        let out = r.validate().unwrap();
        assert!(out.entries.is_empty());
    }

    #[test]
    fn h1_preset_single_claude_validates() {
        let r = ExecutorRosterConfig::preset_single_claude();
        let out = r.validate().unwrap();
        assert_eq!(out.entries.len(), 1);
        assert_eq!(out.entries[0].id, "claude-main");
        assert!(out.entries[0].enabled);
        assert!(r.first_by_tag("main").is_some());
    }

    #[test]
    fn h1_duplicate_id_rejected() {
        let r = ExecutorRosterConfig {
            entries: vec![
                entry("x", "claude-cli", true, &[]),
                entry("x", "codex-cli", true, &[]),
            ],
        };
        assert!(matches!(
            r.validate(),
            Err(ExecutorRosterError::DuplicateId { .. })
        ));
    }

    #[test]
    fn h1_empty_id_rejected() {
        let r = ExecutorRosterConfig {
            entries: vec![entry("", "claude-cli", true, &[])],
        };
        assert!(matches!(r.validate(), Err(ExecutorRosterError::EmptyId)));
    }

    #[test]
    fn h1_empty_adapter_rejected() {
        let r = ExecutorRosterConfig {
            entries: vec![entry("x", "", true, &[])],
        };
        assert!(matches!(
            r.validate(),
            Err(ExecutorRosterError::EmptyAdapter { .. })
        ));
    }

    #[test]
    fn h1_all_disabled_rejected_when_non_empty() {
        let r = ExecutorRosterConfig {
            entries: vec![
                entry("a", "claude-cli", false, &[]),
                entry("b", "codex-cli", false, &[]),
            ],
        };
        assert!(matches!(r.validate(), Err(ExecutorRosterError::NoEnabled)));
    }

    #[test]
    fn h1_zero_timeout_rejected() {
        let mut e = entry("x", "claude-cli", true, &[]);
        e.timeout_override_secs = Some(0);
        let r = ExecutorRosterConfig { entries: vec![e] };
        assert!(matches!(
            r.validate(),
            Err(ExecutorRosterError::ZeroTimeout { .. })
        ));
    }

    #[test]
    fn h1_tag_lookups_pick_enabled_only() {
        let r = ExecutorRosterConfig {
            entries: vec![
                entry("a", "claude-cli", false, &["main"]),
                entry("b", "codex-cli", true, &["main", "fallback"]),
                entry("c", "openai", true, &["fallback"]),
            ],
        };
        let main = r.first_by_tag("main").unwrap();
        assert_eq!(main.id, "b");
        let fb = r.enabled_by_tag("fallback");
        let ids: Vec<&str> = fb.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["b", "c"]);
    }

    #[test]
    fn h1_find_by_id_ignores_enabled() {
        let r = ExecutorRosterConfig {
            entries: vec![
                entry("a", "claude-cli", false, &[]),
                entry("b", "codex-cli", true, &[]),
            ],
        };
        assert!(r.find("a").is_some());
        assert!(r.find("b").is_some());
        assert!(r.find("z").is_none());
    }

    #[test]
    fn h1_role_tags_deduplicated_and_sorted_on_validate() {
        let r = ExecutorRosterConfig {
            entries: vec![entry(
                "x",
                "claude-cli",
                true,
                &["b", "a", "b", "c", "a"],
            )],
        };
        let out = r.validate().unwrap();
        assert_eq!(out.entries[0].role_tags, vec!["a", "b", "c"]);
    }

    #[test]
    fn h1_serde_roundtrip_preserves_entry() {
        let r = ExecutorRosterConfig::preset_single_claude();
        let json = serde_json::to_string(&r).unwrap();
        let back: ExecutorRosterConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn h1_serde_default_preserves_fields_when_missing() {
        // Older state files without new optional fields must still parse.
        let json = r#"{"entries":[{"id":"x","adapter":"claude-cli"}]}"#;
        let r: ExecutorRosterConfig = serde_json::from_str(json).unwrap();
        assert_eq!(r.entries[0].id, "x");
        assert!(r.entries[0].enabled, "default enabled = true");
        assert_eq!(r.entries[0].kind, ExecutorKind::Ai);
        assert!(r.entries[0].model.is_none());
    }

    #[test]
    fn h1_kind_variants_serde() {
        for k in [
            ExecutorKind::Ai,
            ExecutorKind::Api,
            ExecutorKind::System,
            ExecutorKind::Aggregator,
        ] {
            let j = serde_json::to_string(&k).unwrap();
            let back: ExecutorKind = serde_json::from_str(&j).unwrap();
            assert_eq!(back, k);
        }
    }

    #[test]
    fn h1_enabled_filter_preserves_declared_order() {
        let r = ExecutorRosterConfig {
            entries: vec![
                entry("a", "claude-cli", true, &[]),
                entry("b", "codex-cli", false, &[]),
                entry("c", "openai", true, &[]),
            ],
        };
        let en = r.enabled();
        let ids: Vec<&str> = en.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "c"]);
    }
}
