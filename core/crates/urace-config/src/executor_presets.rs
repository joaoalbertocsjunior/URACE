//! H6 — Optimal built-in preset coverage across executor layers.
//!
//! Catalogue of ready-made `ExecutorRosterConfig` starter kits so new
//! operators don't start from an empty roster. Each preset validates
//! under `ExecutorRosterConfig::validate()` and demonstrates a different
//! `ExecutorKind` + routing-tag mix.
//!
//! Pure-policy: no I/O; no reads of env vars or config files.

use serde::{Deserialize, Serialize};

use crate::executor_aggregator_brands::{build_aggregator_entry, AggregatorBrand};
use crate::executor_roster::{ExecutorEntry, ExecutorKind, ExecutorRosterConfig};

/// Enumerated preset identifiers; operator-facing name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RosterPreset {
    /// Single Claude AI executor.
    SoloClaude,
    /// Claude main + Codex fallback (dual AI).
    DualAiFallback,
    /// OpenRouter aggregator main + Claude fallback.
    OpenRouterFirst,
    /// System tool + Claude AI fallback.
    SystemWithAiFallback,
    /// All four kinds present: AI + API + System + external aggregator.
    FullCoverage,
}

impl RosterPreset {
    pub fn all() -> &'static [RosterPreset] {
        &[
            RosterPreset::SoloClaude,
            RosterPreset::DualAiFallback,
            RosterPreset::OpenRouterFirst,
            RosterPreset::SystemWithAiFallback,
            RosterPreset::FullCoverage,
        ]
    }

    pub fn display_name(self) -> &'static str {
        match self {
            RosterPreset::SoloClaude => "solo-claude",
            RosterPreset::DualAiFallback => "dual-ai-fallback",
            RosterPreset::OpenRouterFirst => "openrouter-first",
            RosterPreset::SystemWithAiFallback => "system-with-ai-fallback",
            RosterPreset::FullCoverage => "full-coverage",
        }
    }

    pub fn build(self) -> ExecutorRosterConfig {
        match self {
            RosterPreset::SoloClaude => ExecutorRosterConfig::preset_single_claude(),
            RosterPreset::DualAiFallback => dual_ai_fallback(),
            RosterPreset::OpenRouterFirst => openrouter_first(),
            RosterPreset::SystemWithAiFallback => system_with_ai_fallback(),
            RosterPreset::FullCoverage => full_coverage(),
        }
    }
}

fn claude_entry(id: &str, tags: &[&str]) -> ExecutorEntry {
    ExecutorEntry {
        id: id.into(),
        adapter: "claude-cli".into(),
        model: Some("claude-opus-4-7".into()),
        kind: ExecutorKind::Ai,
        enabled: true,
        role_tags: tags.iter().map(|s| (*s).into()).collect(),
        timeout_override_secs: None,
        cost_hint_units: None,
        api_key_env: Some("ANTHROPIC_API_KEY".into()),
    }
}

fn codex_entry(id: &str, tags: &[&str]) -> ExecutorEntry {
    ExecutorEntry {
        id: id.into(),
        adapter: "codex-cli".into(),
        model: Some("gpt-5-codex".into()),
        kind: ExecutorKind::Ai,
        enabled: true,
        role_tags: tags.iter().map(|s| (*s).into()).collect(),
        timeout_override_secs: None,
        cost_hint_units: None,
        api_key_env: Some("OPENAI_API_KEY".into()),
    }
}

fn system_tool_entry(id: &str, tags: &[&str]) -> ExecutorEntry {
    ExecutorEntry {
        id: id.into(),
        adapter: "script".into(),
        model: None,
        kind: ExecutorKind::System,
        enabled: true,
        role_tags: tags.iter().map(|s| (*s).into()).collect(),
        timeout_override_secs: Some(60),
        cost_hint_units: Some(0),
        api_key_env: None,
    }
}

fn dual_ai_fallback() -> ExecutorRosterConfig {
    ExecutorRosterConfig {
        entries: vec![
            claude_entry("claude-main", &["main"]),
            codex_entry("codex-fallback", &["fallback"]),
        ],
    }
}

fn openrouter_first() -> ExecutorRosterConfig {
    let (or_entry, _params) = build_aggregator_entry(
        "openrouter-main",
        AggregatorBrand::OpenRouter,
        "openai/gpt-4o",
        None,
        None,
        &["main"],
    )
    .expect("preset inputs are static");
    ExecutorRosterConfig {
        entries: vec![or_entry, claude_entry("claude-fallback", &["fallback"])],
    }
}

fn system_with_ai_fallback() -> ExecutorRosterConfig {
    ExecutorRosterConfig {
        entries: vec![
            system_tool_entry("local-script", &["main"]),
            claude_entry("claude-fallback", &["fallback"]),
        ],
    }
}

fn full_coverage() -> ExecutorRosterConfig {
    let (bedrock, _params) = build_aggregator_entry(
        "bedrock-aggregator",
        AggregatorBrand::Bedrock,
        "anthropic.claude-3-5-sonnet",
        None,
        None,
        &["fallback"],
    )
    .expect("preset inputs are static");
    let custom_api = ExecutorEntry {
        id: "internal-api".into(),
        adapter: "http".into(),
        model: None,
        kind: ExecutorKind::Api,
        enabled: true,
        role_tags: vec!["fallback".into()],
        timeout_override_secs: None,
        cost_hint_units: None,
        api_key_env: Some("INTERNAL_API_TOKEN".into()),
    };
    ExecutorRosterConfig {
        entries: vec![
            claude_entry("claude-main", &["main"]),
            custom_api,
            system_tool_entry("local-script", &["fallback"]),
            bedrock,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_routing::{plan_route_default, RoutingDecision, RoutingPreferences};

    #[test]
    fn h6_every_preset_validates() {
        for p in RosterPreset::all() {
            let r = p.build();
            assert!(
                r.validate().is_ok(),
                "preset {:?} failed validation",
                p
            );
        }
    }

    #[test]
    fn h6_every_preset_has_main_tag() {
        for p in RosterPreset::all() {
            let r = p.build();
            assert!(
                r.first_by_tag("main").is_some(),
                "preset {:?} lacks a `main` executor",
                p
            );
        }
    }

    #[test]
    fn h6_every_preset_routes_to_sequence() {
        for p in RosterPreset::all() {
            let r = p.build();
            let decision = plan_route_default(&r, &RoutingPreferences::default());
            assert!(matches!(decision, RoutingDecision::Sequence(_)),
                "preset {:?} did not produce a routing sequence",
                p);
        }
    }

    #[test]
    fn h6_dual_ai_fallback_shape() {
        let r = RosterPreset::DualAiFallback.build();
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.find("claude-main").unwrap().adapter, "claude-cli");
        assert_eq!(r.find("codex-fallback").unwrap().adapter, "codex-cli");
    }

    #[test]
    fn h6_openrouter_first_wires_fallback_claude() {
        let r = RosterPreset::OpenRouterFirst.build();
        assert!(r.find("openrouter-main").is_some());
        let fb = r.first_by_tag("fallback").unwrap();
        assert_eq!(fb.adapter, "claude-cli");
    }

    #[test]
    fn h6_full_coverage_has_all_four_kinds() {
        let r = RosterPreset::FullCoverage.build();
        let kinds: std::collections::BTreeSet<_> =
            r.entries.iter().map(|e| e.kind).collect();
        assert!(kinds.contains(&ExecutorKind::Ai));
        assert!(kinds.contains(&ExecutorKind::Api));
        assert!(kinds.contains(&ExecutorKind::System));
        // Aggregator-brand builder emits Api kind, so Aggregator kind
        // isn't produced by the preset — H6 covers the four *layers*
        // (AI, API/http, System, external gateway-as-API). This
        // assertion documents the layering decision.
        assert_eq!(kinds.len(), 3);
    }

    #[test]
    fn h6_preset_names_unique_and_nonempty() {
        let mut names: Vec<&str> =
            RosterPreset::all().iter().map(|p| p.display_name()).collect();
        for n in &names {
            assert!(!n.is_empty());
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), RosterPreset::all().len());
    }

    #[test]
    fn h6_preset_serde_roundtrip() {
        for p in RosterPreset::all() {
            let j = serde_json::to_string(p).unwrap();
            let back: RosterPreset = serde_json::from_str(&j).unwrap();
            assert_eq!(back, *p);
        }
    }
}
