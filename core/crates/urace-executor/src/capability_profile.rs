//! G216 — AgentCapabilityProfile and ProfileRegistry.
//!
//! Static capability profiles for known agents, used by the HybridAIAgentRouter
//! to route tasks to the best-suited executor per capability dimension.

use crate::executor_class::ExecutorClass;
use std::collections::HashMap;

/// A dimension of AI agent capability.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CapabilityDimension {
    CodeGeneration,
    Reasoning,
    Planning,
    Documentation,
    Review,
    QuickFix,
}

/// Capability profile for a single agent.
#[derive(Debug, Clone)]
pub struct AgentCapabilityProfile {
    pub agent_id: String,
    pub class: ExecutorClass,
    /// Per-dimension scores in [0.0, 1.0]; missing dimensions default to 0.5.
    pub scores: HashMap<CapabilityDimension, f64>,
}

impl AgentCapabilityProfile {
    /// Return the score for a dimension, defaulting to 0.5 if not profiled.
    pub fn score(&self, dim: &CapabilityDimension) -> f64 {
        self.scores.get(dim).copied().unwrap_or(0.5)
    }
}

/// Registry of static capability profiles.
pub struct ProfileRegistry {
    profiles: Vec<AgentCapabilityProfile>,
}

impl ProfileRegistry {
    /// Build the default static registry with OpenHands, Claude, Codex, and OpenAI profiles.
    pub fn default_registry() -> Self {
        let mut profiles = Vec::new();

        // OpenHands — strong code generation, file manipulation
        profiles.push(AgentCapabilityProfile {
            agent_id: "openhands".into(),
            class: ExecutorClass::AIAgent,
            scores: [
                (CapabilityDimension::CodeGeneration, 0.9),
                (CapabilityDimension::Reasoning, 0.8),
                (CapabilityDimension::Planning, 0.7),
                (CapabilityDimension::Documentation, 0.6),
                (CapabilityDimension::Review, 0.7),
                (CapabilityDimension::QuickFix, 0.8),
            ]
            .into(),
        });

        // Claude — strong reasoning, planning, documentation
        profiles.push(AgentCapabilityProfile {
            agent_id: "claude".into(),
            class: ExecutorClass::AIAgent,
            scores: [
                (CapabilityDimension::CodeGeneration, 0.85),
                (CapabilityDimension::Reasoning, 0.95),
                (CapabilityDimension::Planning, 0.9),
                (CapabilityDimension::Documentation, 0.95),
                (CapabilityDimension::Review, 0.9),
                (CapabilityDimension::QuickFix, 0.75),
            ]
            .into(),
        });

        // Codex — optimised for code generation and quick fixes
        profiles.push(AgentCapabilityProfile {
            agent_id: "codex".into(),
            class: ExecutorClass::LLMApi,
            scores: [
                (CapabilityDimension::CodeGeneration, 0.95),
                (CapabilityDimension::Reasoning, 0.7),
                (CapabilityDimension::Planning, 0.6),
                (CapabilityDimension::Documentation, 0.5),
                (CapabilityDimension::Review, 0.65),
                (CapabilityDimension::QuickFix, 0.9),
            ]
            .into(),
        });

        // OpenAI — balanced general-purpose chat/completions (gpt-4o family)
        profiles.push(AgentCapabilityProfile {
            agent_id: "openai".into(),
            class: ExecutorClass::LLMApi,
            scores: [
                (CapabilityDimension::CodeGeneration, 0.88),
                (CapabilityDimension::Reasoning, 0.85),
                (CapabilityDimension::Planning, 0.78),
                (CapabilityDimension::Documentation, 0.82),
                (CapabilityDimension::Review, 0.78),
                (CapabilityDimension::QuickFix, 0.85),
            ]
            .into(),
        });

        Self { profiles }
    }

    pub fn all(&self) -> &[AgentCapabilityProfile] {
        &self.profiles
    }

    pub fn get(&self, agent_id: &str) -> Option<&AgentCapabilityProfile> {
        self.profiles.iter().find(|p| p.agent_id == agent_id)
    }

    /// Return the profile with the highest score for `dim`.
    pub fn best_for(&self, dim: &CapabilityDimension) -> Option<&AgentCapabilityProfile> {
        self.profiles.iter().max_by(|a, b| {
            a.score(dim)
                .partial_cmp(&b.score(dim))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_registry_default_has_four_entries() {
        let reg = ProfileRegistry::default_registry();
        assert_eq!(reg.all().len(), 4);
    }

    #[test]
    fn registry_includes_openai_profile() {
        let reg = ProfileRegistry::default_registry();
        assert!(reg.get("openai").is_some());
    }

    #[test]
    fn best_for_code_generation_is_codex() {
        let reg = ProfileRegistry::default_registry();
        let best = reg.best_for(&CapabilityDimension::CodeGeneration).unwrap();
        assert_eq!(best.agent_id, "codex");
    }

    #[test]
    fn best_for_reasoning_is_claude() {
        let reg = ProfileRegistry::default_registry();
        let best = reg.best_for(&CapabilityDimension::Reasoning).unwrap();
        assert_eq!(best.agent_id, "claude");
    }

    #[test]
    fn best_for_documentation_is_claude() {
        let reg = ProfileRegistry::default_registry();
        let best = reg.best_for(&CapabilityDimension::Documentation).unwrap();
        assert_eq!(best.agent_id, "claude");
    }

    #[test]
    fn profile_score_defaults_to_half() {
        let profile = AgentCapabilityProfile {
            agent_id: "test".into(),
            class: ExecutorClass::AIAgent,
            scores: HashMap::new(),
        };
        assert_eq!(profile.score(&CapabilityDimension::Planning), 0.5);
    }
}
