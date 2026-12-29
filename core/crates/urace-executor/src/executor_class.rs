//! G172 — ExecutorClass enum and per-class safety profiles.
//!
//! Each class carries a TrustLevel that gates admission checks.
//! Classes are used by input/output validators and the retry engine.

use serde::{Deserialize, Serialize};

/// Classification of an executor by its integration pattern and trust boundary.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutorClass {
    /// Full AI agent (OpenHands, Claude agentic mode): can read/write files, run code.
    #[default]
    AIAgent,
    /// LLM API (pure text in/out): no file access, low blast radius.
    LLMApi,
    /// Native OS process: argv-based, no AI, highest risk of injection.
    NativeProcess,
    /// MCP server: JSON-RPC tool calls, sandboxed by MCP protocol.
    McpServer,
    /// Remote P2P peer: untrusted, output treated as advisory.
    P2PPeer,
    /// External HTTP/REST API: third-party service, response not trusted.
    ExternalApi,
}

/// Trust level associated with an executor class.
///
/// Higher trust = fewer admission checks, more output leeway.
/// Lower trust = stricter validation, potential quarantine on failure.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TrustLevel {
    /// Untrusted: full quarantine on first failure, output scanned aggressively.
    Untrusted,
    /// Low trust: output scanned, failures tracked.
    Low,
    /// Medium trust: standard validation, retry on transient errors.
    Medium,
    /// High trust: minimal scanning, long retry budget.
    High,
}

impl ExecutorClass {
    pub fn trust_level(&self) -> TrustLevel {
        match self {
            ExecutorClass::AIAgent => TrustLevel::Medium,
            ExecutorClass::LLMApi => TrustLevel::Medium,
            ExecutorClass::NativeProcess => TrustLevel::Low,
            ExecutorClass::McpServer => TrustLevel::Medium,
            ExecutorClass::P2PPeer => TrustLevel::Untrusted,
            ExecutorClass::ExternalApi => TrustLevel::Low,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ExecutorClass::AIAgent => "ai_agent",
            ExecutorClass::LLMApi => "llm_api",
            ExecutorClass::NativeProcess => "native_process",
            ExecutorClass::McpServer => "mcp_server",
            ExecutorClass::P2PPeer => "p2p_peer",
            ExecutorClass::ExternalApi => "external_api",
        }
    }
}

/// A task specification submitted to an executor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub goal_id: String,
    pub capability_tag: String,
    pub description: String,
    #[serde(default)]
    pub preferred_class: ExecutorClass,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    #[serde(default)]
    pub sla_ms: u64,
    /// When true, the dispatcher wraps this spec in a `RefineLoop` (A1).
    #[serde(default)]
    pub refine_enabled: bool,
    /// Context string prepended to the description (used by refine loop critique injection).
    #[serde(default)]
    pub prepended_context: Option<String>,
}

fn default_max_tokens() -> u32 {
    4096
}

impl TaskSpec {
    pub fn new(goal_id: impl Into<String>, capability_tag: impl Into<String>) -> Self {
        TaskSpec {
            goal_id: goal_id.into(),
            capability_tag: capability_tag.into(),
            description: String::new(),
            preferred_class: ExecutorClass::default(),
            max_tokens: default_max_tokens(),
            sla_ms: 0,
            refine_enabled: false,
            prepended_context: None,
        }
    }

    /// Return a clone of this spec with `refine_enabled = true`.
    pub fn with_refine_enabled(mut self) -> Self {
        self.refine_enabled = true;
        self
    }

    /// Return a clone of this spec with `ctx` prepended to description.
    pub fn with_prepended_critique(&self, ctx: &str) -> Self {
        let mut s = self.clone();
        s.prepended_context = Some(ctx.to_owned());
        s.description = format!("{ctx}\n\n{}", self.description);
        s
    }
}

/// Registry of known executor class instances; keyed by logical agent ID.
pub struct ExecutorRegistry {
    entries: Vec<(String, ExecutorClass)>,
}

impl ExecutorRegistry {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn register(&mut self, agent_id: impl Into<String>, class: ExecutorClass) {
        self.entries.push((agent_id.into(), class));
    }

    pub fn class_for(&self, agent_id: &str) -> Option<ExecutorClass> {
        self.entries
            .iter()
            .find(|(id, _)| id == agent_id)
            .map(|(_, c)| c.clone())
    }
}

impl Default for ExecutorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_level() {
        assert_eq!(ExecutorClass::AIAgent.trust_level(), TrustLevel::Medium);
        assert_eq!(ExecutorClass::NativeProcess.trust_level(), TrustLevel::Low);
        assert_eq!(ExecutorClass::P2PPeer.trust_level(), TrustLevel::Untrusted);
    }

    #[test]
    fn task_spec_new() {
        let spec = TaskSpec::new("goal-1", "code_generation");
        assert_eq!(spec.goal_id, "goal-1");
        assert_eq!(spec.capability_tag, "code_generation");
        assert_eq!(spec.max_tokens, 4096);
    }

    #[test]
    fn executor_registry_lookup() {
        let mut reg = ExecutorRegistry::new();
        reg.register("openhands", ExecutorClass::AIAgent);
        assert_eq!(reg.class_for("openhands"), Some(ExecutorClass::AIAgent));
        assert_eq!(reg.class_for("unknown"), None);
    }
}
