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
    /// Return the baseline trust level for this class.
    ///
    /// Trust levels are conservative defaults; operators may not lower them
    /// below these values without an authority gate approval.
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

    /// Human-readable label used in telemetry and log output.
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
///
/// `capability_tag` identifies the skill required (e.g. `"code_generation"`,
/// `"planning"`, `"review"`). The executor selects tools and prompt strategies
/// based on this tag.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    /// Unique goal or task ID this spec was derived from.
    pub goal_id: String,
    /// Capability tag that determines routing and executor selection.
    pub capability_tag: String,
    /// Human-readable task description passed to the executor.
    pub description: String,
    /// Executor class hint (router may override based on capability profiles).
    #[serde(default)]
    pub preferred_class: ExecutorClass,
    /// Maximum tokens the executor may use for this task.
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    /// Soft time budget in milliseconds (0 = no limit).
    #[serde(default)]
    pub sla_ms: u64,
}

fn default_max_tokens() -> u32 { 4096 }

impl TaskSpec {
    /// Construct a minimal TaskSpec for testing.
    pub fn new(goal_id: impl Into<String>, capability_tag: impl Into<String>) -> Self {
        TaskSpec {
            goal_id: goal_id.into(),
            capability_tag: capability_tag.into(),
            description: String::new(),
            preferred_class: ExecutorClass::default(),
            max_tokens: default_max_tokens(),
            sla_ms: 0,
        }
    }
}

/// Registry of known executor class instances; keyed by logical agent ID.
pub struct ExecutorRegistry {
    entries: Vec<(String, ExecutorClass)>,
}

impl ExecutorRegistry {
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    pub fn register(&mut self, agent_id: impl Into<String>, class: ExecutorClass) {
        self.entries.push((agent_id.into(), class));
    }

    pub fn class_for(&self, agent_id: &str) -> Option<ExecutorClass> {
        self.entries.iter()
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
