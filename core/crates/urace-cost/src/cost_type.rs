use serde::{Deserialize, Serialize};
use std::fmt;

/// Structured classification of a cost record by what kind of operation produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CostType {
    /// LLM inference call (token-based pricing).
    #[default]
    Inference,
    /// External tool or agent execution (time/compute-based).
    Execution,
    /// Settlement rail transaction (gas, channel fees, etc.).
    Settlement,
    /// P2P routing decision — bid accepted from a remote peer.
    P2PRouting,
    /// Internal overhead (journal writes, reputation updates, etc.).
    Overhead,
}

impl fmt::Display for CostType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CostType::Inference => write!(f, "inference"),
            CostType::Execution => write!(f, "execution"),
            CostType::Settlement => write!(f, "settlement"),
            CostType::P2PRouting => write!(f, "p2p_routing"),
            CostType::Overhead => write!(f, "overhead"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_type_default_is_inference() {
        assert_eq!(CostType::default(), CostType::Inference);
    }

    #[test]
    fn cost_type_display() {
        assert_eq!(CostType::P2PRouting.to_string(), "p2p_routing");
        assert_eq!(CostType::Settlement.to_string(), "settlement");
    }

    #[test]
    fn cost_type_roundtrips_json() {
        let v = serde_json::to_string(&CostType::Execution).unwrap();
        let back: CostType = serde_json::from_str(&v).unwrap();
        assert_eq!(back, CostType::Execution);
    }

    #[test]
    fn old_jsonl_record_deserializes_with_defaults() {
        let json = r#"{"provider":"openai","model":"gpt-4o","operation_id":"op1","session_id":"s1","input_tokens":100,"output_tokens":50,"cache_read_tokens":0,"cache_write_tokens":0,"cost_usd":0.01,"latency_ms":200.0,"at":"2026-12-13T00:00:00Z"}"#;
        let record: super::super::cost_tracker::CostRecord = serde_json::from_str(json).unwrap();
        assert_eq!(record.cost_type, CostType::Inference);
        assert!(record.goal_id.is_none());
        assert!(record.executor_class.is_none());
    }
}
