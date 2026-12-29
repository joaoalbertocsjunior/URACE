//! OTel span enrichment with URACE provenance attributes.
//!
//! Wraps a logical dispatch span and exposes the standard `urace.*`
//! attribute keys so they can be forwarded to any OTel SDK backend.

use std::collections::HashMap;

/// OTel attribute key constants for URACE provenance.
pub const ATTR_GOAL_ID: &str = "urace.goal_id";
pub const ATTR_COST_TYPE: &str = "urace.cost_type";
pub const ATTR_EXECUTOR_CLASS: &str = "urace.executor_class";
pub const ATTR_TRIGGER_CHAIN_DEPTH: &str = "urace.trigger_chain_depth";
pub const ATTR_AUTHORITY_GRANT_ID: &str = "urace.authority_grant_id";

/// A lightweight span carrying URACE provenance attributes.
/// Attach to your OTel `Span` via `span.set_attribute(k, v)` for each pair.
pub struct DispatchSpan {
    attributes: HashMap<String, String>,
}

impl DispatchSpan {
    /// Create a span enriched with all five provenance attributes.
    pub fn new(
        goal_id: &str,
        cost_type: &str,
        executor_class: &str,
        trigger_chain_depth: usize,
        authority_grant_id: &str,
    ) -> Self {
        let mut attributes = HashMap::new();
        attributes.insert(ATTR_GOAL_ID.into(), goal_id.into());
        attributes.insert(ATTR_COST_TYPE.into(), cost_type.into());
        attributes.insert(ATTR_EXECUTOR_CLASS.into(), executor_class.into());
        attributes.insert(
            ATTR_TRIGGER_CHAIN_DEPTH.into(),
            trigger_chain_depth.to_string(),
        );
        attributes.insert(ATTR_AUTHORITY_GRANT_ID.into(), authority_grant_id.into());
        DispatchSpan { attributes }
    }

    /// All span attributes as `(key, value)` string pairs.
    pub fn attributes(&self) -> &HashMap<String, String> {
        &self.attributes
    }

    /// Look up a single attribute by key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attributes.get(key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_span_carries_goal_id() {
        let span = DispatchSpan::new("goal-123", "Inference", "AIAgent", 2, "grant-456");
        let attrs = span.attributes();
        assert_eq!(
            attrs.get(ATTR_GOAL_ID).map(String::as_str),
            Some("goal-123")
        );
        assert_eq!(
            attrs.get(ATTR_COST_TYPE).map(String::as_str),
            Some("Inference")
        );
        assert_eq!(
            attrs.get(ATTR_EXECUTOR_CLASS).map(String::as_str),
            Some("AIAgent")
        );
        assert_eq!(
            attrs.get(ATTR_TRIGGER_CHAIN_DEPTH).map(String::as_str),
            Some("2")
        );
        assert_eq!(
            attrs.get(ATTR_AUTHORITY_GRANT_ID).map(String::as_str),
            Some("grant-456")
        );
    }

    #[test]
    fn dispatch_span_get_returns_value() {
        let span = DispatchSpan::new("g1", "Execution", "NativeProcess", 0, "grant-1");
        assert_eq!(span.get(ATTR_GOAL_ID), Some("g1"));
        assert_eq!(span.get("unknown.key"), None);
    }
}
