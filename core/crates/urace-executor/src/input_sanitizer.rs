//! Per-class input sanitization applied to TaskSpec before dispatch.
//!
//! Each ExecutorClass has distinct trust assumptions and attack surfaces:
//! - NativeProcess: shell metacharacters can escape into the OS
//! - AIAgent: oversized descriptions enable prompt injection via context flooding
//! - LLMApi: null bytes truncate prompts at C-string boundaries in some models
//! - P2PPeer: peer_id fields must be UUID-shaped to prevent routing abuse

use crate::executor_class::ExecutorClass;
use crate::routing::TaskSpec;

const AI_AGENT_MAX_DESCRIPTION_BYTES: usize = 8192;

/// Sanitize `spec` fields in-place for the given executor class.
/// Returns the sanitized spec.
pub fn sanitize_for_class(mut spec: TaskSpec, class: &ExecutorClass) -> TaskSpec {
    match class {
        ExecutorClass::NativeProcess => {
            spec.capability = strip_metachar(&spec.capability);
            sanitize_extra_strings(&mut spec, strip_metachar);
        }
        ExecutorClass::AIAgent => {
            if let Some(desc) = spec.extra.get_mut("description") {
                if let Some(s) = desc.as_str() {
                    if s.len() > AI_AGENT_MAX_DESCRIPTION_BYTES {
                        *desc = serde_json::Value::String(
                            s[..AI_AGENT_MAX_DESCRIPTION_BYTES].to_string(),
                        );
                    }
                }
            }
        }
        ExecutorClass::LLMApi => {
            spec.capability = spec.capability.replace('\0', "");
            sanitize_extra_strings(&mut spec, |s| s.replace('\0', ""));
        }
        ExecutorClass::P2PPeer => {
            if let Some(peer_id) = spec.extra.get_mut("peer_id") {
                if let Some(s) = peer_id.as_str() {
                    if !is_uuid_shaped(s) {
                        *peer_id = serde_json::Value::String(String::new());
                    }
                }
            }
        }
        _ => {}
    }
    spec
}

fn strip_metachar(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(
                c,
                '`' | '$' | '!' | '&' | '|' | ';' | '<' | '>' | '(' | ')' | '{' | '}'
            )
        })
        .collect()
}

fn sanitize_extra_strings(spec: &mut TaskSpec, f: impl Fn(&str) -> String) {
    for v in spec.extra.values_mut() {
        if let serde_json::Value::String(s) = v {
            *s = f(s);
        }
    }
}

fn is_uuid_shaped(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn spec_with_capability(cap: &str) -> TaskSpec {
        TaskSpec {
            capability: cap.to_string(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: HashMap::new(),
        }
    }

    fn spec_with_extra(cap: &str, key: &str, val: &str) -> TaskSpec {
        let mut s = spec_with_capability(cap);
        s.extra
            .insert(key.to_string(), serde_json::Value::String(val.to_string()));
        s
    }

    #[test]
    fn native_process_metachar_stripped_from_capability() {
        let spec = spec_with_capability("code$()gen");
        let out = sanitize_for_class(spec, &ExecutorClass::NativeProcess);
        assert!(!out.capability.contains('$'), "$ must be stripped");
        assert!(!out.capability.contains('('), "( must be stripped");
        assert!(
            out.capability.contains("codegen"),
            "alphanumeric chars preserved"
        );
    }

    #[test]
    fn native_process_metachar_stripped_from_extra_fields() {
        let spec = spec_with_extra("test", "goal", "run && rm -rf /");
        let out = sanitize_for_class(spec, &ExecutorClass::NativeProcess);
        let goal = out.extra["goal"].as_str().unwrap();
        assert!(!goal.contains('&'), "& must be stripped from extra fields");
    }

    #[test]
    fn ai_agent_description_truncated_at_8kb() {
        let long_desc = "x".repeat(AI_AGENT_MAX_DESCRIPTION_BYTES + 100);
        let spec = spec_with_extra("planning", "description", &long_desc);
        let out = sanitize_for_class(spec, &ExecutorClass::AIAgent);
        let desc = out.extra["description"].as_str().unwrap();
        assert_eq!(
            desc.len(),
            AI_AGENT_MAX_DESCRIPTION_BYTES,
            "must truncate at 8192 bytes"
        );
    }

    #[test]
    fn ai_agent_short_description_unchanged() {
        let spec = spec_with_extra("planning", "description", "short task");
        let out = sanitize_for_class(spec, &ExecutorClass::AIAgent);
        assert_eq!(out.extra["description"].as_str().unwrap(), "short task");
    }

    #[test]
    fn llm_api_null_bytes_stripped_from_capability() {
        let spec = spec_with_capability("code\0gen\0eration");
        let out = sanitize_for_class(spec, &ExecutorClass::LLMApi);
        assert!(
            !out.capability.contains('\0'),
            "null bytes must be stripped"
        );
        assert!(out.capability.contains("codegeneration"));
    }

    #[test]
    fn p2p_peer_invalid_uuid_cleared() {
        let spec = spec_with_extra("routing", "peer_id", "not-a-uuid");
        let out = sanitize_for_class(spec, &ExecutorClass::P2PPeer);
        assert_eq!(
            out.extra["peer_id"].as_str().unwrap(),
            "",
            "invalid UUID must be cleared"
        );
    }

    #[test]
    fn p2p_peer_valid_uuid_preserved() {
        let uuid = "550e8400-e29b-41d4-a716-446655440000";
        let spec = spec_with_extra("routing", "peer_id", uuid);
        let out = sanitize_for_class(spec, &ExecutorClass::P2PPeer);
        assert_eq!(out.extra["peer_id"].as_str().unwrap(), uuid);
    }

    #[test]
    fn unrecognized_class_passes_through_unchanged() {
        let spec = spec_with_capability("task$(with)metachar");
        let out = sanitize_for_class(spec.clone(), &ExecutorClass::McpServer);
        assert_eq!(
            out.capability, spec.capability,
            "McpServer class must not alter input"
        );
    }
}
