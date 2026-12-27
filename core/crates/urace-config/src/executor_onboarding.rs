//! H7 — Executor-based project onboarding (`urace onboard <path>`).
//!
//! Given a `ProjectProfile` (metadata gathered by the CLI by inspecting
//! the filesystem — repo kind, primary language, LOC, available API-key
//! env vars), returns a recommended roster preset + routing preferences
//! + human-readable notes.
//!
//! Pure-policy: this module does **not** touch the filesystem or env.
//! The caller is responsible for building `ProjectProfile`; this module
//! only encodes the "given signals → which preset" decision tree.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::executor_presets::RosterPreset;
use crate::executor_routing::RoutingPreferences;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepoKind {
    Fresh,
    Single,
    Monorepo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectProfile {
    pub primary_language: String,
    pub loc_estimate: u64,
    pub has_tests: bool,
    pub repo_kind: RepoKind,
    /// Env var names present in the operator's environment at onboarding
    /// time. Used to pick an executor preset with matching credentials.
    pub available_api_key_envs: BTreeSet<String>,
}

impl Default for ProjectProfile {
    fn default() -> Self {
        ProjectProfile {
            primary_language: String::new(),
            loc_estimate: 0,
            has_tests: false,
            repo_kind: RepoKind::Fresh,
            available_api_key_envs: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingPlan {
    pub recommended_preset: RosterPreset,
    pub routing_prefs: RoutingPreferences,
    pub notes: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum OnboardingError {
    #[error("project profile has empty primary_language")]
    EmptyLanguage,
}

const LARGE_REPO_LOC_THRESHOLD: u64 = 100_000;

/// Decision tree:
///
/// 1. Validate inputs (non-empty language).
/// 2. If `OPENROUTER_API_KEY` present → `OpenRouterFirst`.
/// 3. If both `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` present → `DualAiFallback`.
/// 4. If only `ANTHROPIC_API_KEY` present:
///    - Monorepo or LOC > threshold → `DualAiFallback` (Claude main, note
///      "configure codex-fallback env var").
///    - Otherwise → `SoloClaude`.
/// 5. If only `OPENAI_API_KEY` present → `DualAiFallback` (preset entry
///    order has codex as fallback — note to re-tag for main).
/// 6. No API keys → `SystemWithAiFallback` with a note that AI keys are
///    required to use the fallback.
///
/// Notes include test-hygiene reminders and `urace install` pointer when
/// the profile lacks tests.
pub fn recommend_onboarding(
    profile: &ProjectProfile,
) -> Result<OnboardingPlan, OnboardingError> {
    if profile.primary_language.is_empty() {
        return Err(OnboardingError::EmptyLanguage);
    }
    let keys = &profile.available_api_key_envs;
    let has_anthropic = keys.contains("ANTHROPIC_API_KEY");
    let has_openai = keys.contains("OPENAI_API_KEY");
    let has_openrouter = keys.contains("OPENROUTER_API_KEY");

    let mut notes = Vec::new();
    if !profile.has_tests {
        notes.push(
            "no test files detected; enabling `urace install` baseline gates is recommended".into(),
        );
    }
    if matches!(profile.repo_kind, RepoKind::Monorepo) {
        notes.push("monorepo detected; consider per-crate roster overrides".into());
    }

    let preset = if has_openrouter {
        notes.push("OpenRouter detected; main routes through the aggregator".into());
        RosterPreset::OpenRouterFirst
    } else if has_anthropic && has_openai {
        RosterPreset::DualAiFallback
    } else if has_anthropic {
        let heavy = matches!(profile.repo_kind, RepoKind::Monorepo)
            || profile.loc_estimate > LARGE_REPO_LOC_THRESHOLD;
        if heavy {
            notes.push("large codebase: provision OPENAI_API_KEY for the fallback slot".into());
            RosterPreset::DualAiFallback
        } else {
            RosterPreset::SoloClaude
        }
    } else if has_openai {
        notes.push(
            "only OPENAI_API_KEY detected; rename `codex-fallback` to a main role tag".into(),
        );
        RosterPreset::DualAiFallback
    } else {
        notes.push(
            "no AI API keys detected; the preset `claude-fallback` slot is unusable until one is provisioned".into(),
        );
        RosterPreset::SystemWithAiFallback
    };

    let routing_prefs = RoutingPreferences::default();

    Ok(OnboardingPlan { recommended_preset: preset, routing_prefs, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(lang: &str, loc: u64, kind: RepoKind, keys: &[&str]) -> ProjectProfile {
        ProjectProfile {
            primary_language: lang.into(),
            loc_estimate: loc,
            has_tests: true,
            repo_kind: kind,
            available_api_key_envs: keys.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn h7_empty_language_rejected() {
        let p = profile("", 0, RepoKind::Fresh, &[]);
        assert!(matches!(
            recommend_onboarding(&p),
            Err(OnboardingError::EmptyLanguage)
        ));
    }

    #[test]
    fn h7_openrouter_present_wins() {
        let p = profile(
            "rust",
            10_000,
            RepoKind::Single,
            &["OPENROUTER_API_KEY", "ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
        );
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::OpenRouterFirst);
    }

    #[test]
    fn h7_both_claude_openai_gets_dual() {
        let p = profile(
            "rust",
            10_000,
            RepoKind::Single,
            &["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
        );
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::DualAiFallback);
    }

    #[test]
    fn h7_only_anthropic_small_single_gets_solo() {
        let p = profile("rust", 5_000, RepoKind::Single, &["ANTHROPIC_API_KEY"]);
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::SoloClaude);
    }

    #[test]
    fn h7_only_anthropic_monorepo_escalates_to_dual() {
        let p = profile("rust", 5_000, RepoKind::Monorepo, &["ANTHROPIC_API_KEY"]);
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::DualAiFallback);
        assert!(plan.notes.iter().any(|n| n.contains("large codebase")
            || n.contains("monorepo")));
    }

    #[test]
    fn h7_only_anthropic_large_loc_escalates_to_dual() {
        let p = profile(
            "rust",
            200_000,
            RepoKind::Single,
            &["ANTHROPIC_API_KEY"],
        );
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::DualAiFallback);
    }

    #[test]
    fn h7_only_openai_gets_dual_with_note() {
        let p = profile("rust", 5_000, RepoKind::Single, &["OPENAI_API_KEY"]);
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::DualAiFallback);
        assert!(plan
            .notes
            .iter()
            .any(|n| n.contains("OPENAI_API_KEY")));
    }

    #[test]
    fn h7_no_keys_falls_back_to_system_preset() {
        let p = profile("rust", 1_000, RepoKind::Fresh, &[]);
        let plan = recommend_onboarding(&p).unwrap();
        assert_eq!(plan.recommended_preset, RosterPreset::SystemWithAiFallback);
        assert!(plan.notes.iter().any(|n| n.contains("no AI API keys")));
    }

    #[test]
    fn h7_notes_include_install_hint_when_no_tests() {
        let mut p = profile("rust", 1_000, RepoKind::Single, &["ANTHROPIC_API_KEY"]);
        p.has_tests = false;
        let plan = recommend_onboarding(&p).unwrap();
        assert!(plan.notes.iter().any(|n| n.contains("urace install")));
    }

    #[test]
    fn h7_monorepo_always_emits_monorepo_note() {
        let p = profile(
            "rust",
            5_000,
            RepoKind::Monorepo,
            &["ANTHROPIC_API_KEY", "OPENAI_API_KEY"],
        );
        let plan = recommend_onboarding(&p).unwrap();
        assert!(plan.notes.iter().any(|n| n.contains("monorepo")));
    }

    #[test]
    fn h7_recommended_preset_builds_and_validates() {
        let p = profile("rust", 1_000, RepoKind::Single, &["ANTHROPIC_API_KEY"]);
        let plan = recommend_onboarding(&p).unwrap();
        let roster = plan.recommended_preset.build();
        assert!(roster.validate().is_ok());
    }

    #[test]
    fn h7_plan_serde_roundtrip() {
        let p = profile("rust", 1_000, RepoKind::Fresh, &["ANTHROPIC_API_KEY"]);
        let plan = recommend_onboarding(&p).unwrap();
        let j = serde_json::to_string(&plan).unwrap();
        let back: OnboardingPlan = serde_json::from_str(&j).unwrap();
        assert_eq!(back, plan);
    }
}
