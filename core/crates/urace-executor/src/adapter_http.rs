//! Shared HTTP helpers for LLM API adapters.
//!
//! Not for external consumers — `pub(crate)` only. Used by
//! `claude_agent_adapter`, `codex_adapter`, and `openai_adapter` to avoid
//! duplicating prompt-build and response-parsing logic.

use crate::executor_class::TaskSpec;

/// Build the user-visible prompt for an LLM API call.
///
/// Rule: use `spec.description` if non-empty, otherwise `spec.capability_tag`.
/// If `spec.prepended_context` is present, prepend it with a blank-line separator.
pub(crate) fn build_prompt(spec: &TaskSpec) -> String {
    let body = if spec.description.is_empty() {
        spec.capability_tag.as_str()
    } else {
        spec.description.as_str()
    };
    match spec.prepended_context.as_deref() {
        Some(ctx) if !ctx.is_empty() => format!("{ctx}\n\n{body}"),
        _ => body.to_owned(),
    }
}

/// Clip arbitrary error body to the first `max` chars for inclusion in a
/// user-facing `error_message`. Collapses whitespace so the one-line message
/// is terminal-friendly.
pub(crate) fn clip_body(body: &str, max: usize) -> String {
    let collapsed: String = body
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = collapsed.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_owned()
    } else {
        trimmed.chars().take(max).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_prompt_uses_description_when_present() {
        let mut spec = TaskSpec::new("g1", "cap");
        spec.description = "do the thing".into();
        assert_eq!(build_prompt(&spec), "do the thing");
    }

    #[test]
    fn build_prompt_falls_back_to_capability_tag() {
        let spec = TaskSpec::new("g1", "cap_tag");
        assert_eq!(build_prompt(&spec), "cap_tag");
    }

    #[test]
    fn build_prompt_prepends_context_with_blank_line() {
        let mut spec = TaskSpec::new("g1", "cap_tag");
        spec.prepended_context = Some("CTX".into());
        assert_eq!(build_prompt(&spec), "CTX\n\ncap_tag");
    }

    #[test]
    fn build_prompt_ignores_empty_context() {
        let mut spec = TaskSpec::new("g1", "cap");
        spec.description = "body".into();
        spec.prepended_context = Some(String::new());
        assert_eq!(build_prompt(&spec), "body");
    }

    #[test]
    fn clip_body_truncates_long_body() {
        let body = "a".repeat(500);
        let clipped = clip_body(&body, 200);
        assert_eq!(clipped.chars().count(), 200);
    }

    #[test]
    fn clip_body_strips_newlines() {
        let out = clip_body("line1\nline2", 200);
        assert_eq!(out, "line1 line2");
    }
}
