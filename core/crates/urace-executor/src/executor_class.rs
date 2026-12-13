use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ExecutorClass { AIAgent, LLMApi, NativeProcess, McpServer, P2PPeer, ExternalApi }

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TrustLevel { Sandboxed, Privileged, Federated }

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutorRegistration { pub trust_level: TrustLevel, pub retry_policy_key: &'static str }

#[derive(Clone, Debug)]
pub struct ExecutorRegistry { entries: HashMap<ExecutorClass, ExecutorRegistration> }

impl Default for ExecutorRegistry { fn default() -> Self { Self::new() } }
impl ExecutorRegistry {
    pub fn new() -> Self {
        let mut entries = HashMap::new();
        for (class, trust_level, retry_policy_key) in [
            (ExecutorClass::AIAgent, TrustLevel::Sandboxed, "ai_agent"),
            (ExecutorClass::LLMApi, TrustLevel::Sandboxed, "llm_api"),
            (ExecutorClass::NativeProcess, TrustLevel::Privileged, "native_process"),
            (ExecutorClass::McpServer, TrustLevel::Sandboxed, "mcp_server"),
            (ExecutorClass::P2PPeer, TrustLevel::Federated, "p2p_peer"),
            (ExecutorClass::ExternalApi, TrustLevel::Privileged, "external_api"),
        ] { entries.insert(class, ExecutorRegistration { trust_level, retry_policy_key }); }
        Self { entries }
    }
    pub fn get(&self, class: ExecutorClass) -> Option<ExecutorRegistration> { self.entries.get(&class).copied() }
    pub fn trust_level(&self, class: ExecutorClass) -> Option<TrustLevel> { self.get(class).map(|r| r.trust_level) }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn registry_returns_correct_trust_level_per_class() {
        let registry = ExecutorRegistry::new();
        for (class, expected) in [(ExecutorClass::AIAgent,TrustLevel::Sandboxed),(ExecutorClass::LLMApi,TrustLevel::Sandboxed),(ExecutorClass::NativeProcess,TrustLevel::Privileged),(ExecutorClass::McpServer,TrustLevel::Sandboxed),(ExecutorClass::P2PPeer,TrustLevel::Federated),(ExecutorClass::ExternalApi,TrustLevel::Privileged)] { assert_eq!(registry.trust_level(class),Some(expected)); }
    }
}
