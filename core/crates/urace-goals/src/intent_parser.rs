//! Freeform text → structured goal intent.
//!
//! No LLM dependency — keyword/regex heuristics only.

/// A single subtask derived from a split clause in the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskSpec {
    /// Capability required (derived from scope keyword match on the clause).
    pub capability: String,
    /// Version hint extracted from patterns like `"v1.2"` or `"version 2"`.
    pub version_hint: Option<String>,
    /// SLA in milliseconds extracted from `"within 500ms"` or `"under 1s"`.
    pub sla_ms: Option<u64>,
}

/// Output of `IntentParser::parse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedIntent {
    /// Trimmed input text, capped at 120 chars.
    pub title: String,
    /// Best-matching scope keyword; `"general"` when none match.
    pub scope: String,
    /// 80 when urgency keywords are present, 50 otherwise.
    pub priority: u8,
    /// Subtasks when split-connectors are found in the text; empty otherwise.
    pub subtasks: Vec<SubtaskSpec>,
}

/// Stateless parser — construct once, call `parse` many times.
pub struct IntentParser;

const KNOWN_SCOPES: &[(&str, &[&str])] = &[
    ("executor",      &["executor", "execution", "runner", "execute"]),
    ("coverage",      &["coverage", "test coverage", "uncovered", "untested"]),
    ("performance",   &["performance", "latency", "throughput", "slow", "speed", "fast"]),
    ("memory",        &["memory", "heap", "allocation", "leak", "oom", "ram"]),
    ("cost",          &["cost", "spend", "savings", "ucr", "budget", "expensive"]),
    ("security",      &["security", "auth", "vulnerability", "cve", "exploit", "permission"]),
    ("documentation", &["documentation", "docs", "readme", "comment", "explain"]),
    ("testing",       &["testing", "test", "spec", "assertion", "fixture"]),
];

const URGENCY_KEYWORDS: &[&str] = &["urgent", "critical", "block", "blocking", "immediately", "asap"];

// Connectors that indicate separate subtasks.
const SPLIT_CONNECTORS: &[&str] = &[" and ", " then ", " also ", " plus ", " as well as "];

impl IntentParser {
    pub fn parse(text: &str) -> ParsedIntent {
        let trimmed = text.trim();
        let title = if trimmed.len() > 120 {
            trimmed[..120].trim_end().to_owned()
        } else {
            trimmed.to_owned()
        };

        let lower = trimmed.to_lowercase();

        let scope = scope_for(&lower);

        let priority = if URGENCY_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
            80
        } else {
            50
        };

        let subtasks = split_into_subtasks(&lower);

        ParsedIntent { title, scope, priority, subtasks }
    }
}

/// Extract scope from lowercased text.
fn scope_for(lower: &str) -> String {
    KNOWN_SCOPES
        .iter()
        .find(|(_, keywords)| keywords.iter().any(|kw| lower.contains(kw)))
        .map(|(scope, _)| scope.to_string())
        .unwrap_or_else(|| "general".to_owned())
}

/// Split text at connectors and produce a `SubtaskSpec` per segment.
/// Returns empty vec when no connectors are found.
fn split_into_subtasks(lower: &str) -> Vec<SubtaskSpec> {
    // Find the first matching connector and its position.
    let split_pos = SPLIT_CONNECTORS
        .iter()
        .filter_map(|&conn| lower.find(conn).map(|pos| (pos, conn.len())))
        .min_by_key(|(pos, _)| *pos);

    let Some((pos, conn_len)) = split_pos else {
        return vec![];
    };

    let left = lower[..pos].trim();
    let right = lower[pos + conn_len..].trim();

    if left.is_empty() || right.is_empty() {
        return vec![];
    }

    vec![subtask_from_clause(left), subtask_from_clause(right)]
}

fn subtask_from_clause(clause: &str) -> SubtaskSpec {
    let capability = scope_for(clause);
    let version_hint = extract_version(clause);
    let sla_ms = extract_sla_ms(clause);
    SubtaskSpec { capability, version_hint, sla_ms }
}

/// Extract version patterns: `v1.2`, `v2`, `version 3`.
fn extract_version(text: &str) -> Option<String> {
    // Try "v<digits>" or "v<digits>.<digits>"
    let v_prefix = text.find('v').and_then(|i| {
        let rest = &text[i + 1..];
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let ver = &rest[..end];
        if ver.is_empty() || !ver.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            None
        } else {
            Some(format!("v{ver}"))
        }
    });
    if v_prefix.is_some() {
        return v_prefix;
    }

    // Try "version <digits>"
    if let Some(pos) = text.find("version ") {
        let rest = &text[pos + 8..];
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let ver = rest[..end].trim();
        if !ver.is_empty() {
            return Some(format!("v{ver}"));
        }
    }

    None
}

/// Extract SLA: `within 500ms`, `under 1s`, `in 2s`.
fn extract_sla_ms(text: &str) -> Option<u64> {
    for prefix in &["within ", "under ", "in "] {
        if let Some(pos) = text.find(prefix) {
            let rest = &text[pos + prefix.len()..];
            let num_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let num_str = &rest[..num_end];
            let suffix = rest[num_end..].trim_start();
            if let Ok(n) = num_str.parse::<u64>() {
                if suffix.starts_with("ms") {
                    return Some(n);
                } else if suffix.starts_with('s') {
                    return Some(n * 1000);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_executor_scope() {
        let p = IntentParser::parse("reduce memory usage in executor");
        assert!(p.scope == "executor" || p.scope == "memory");
        assert!(!p.title.is_empty());
        assert_eq!(p.priority, 50);
    }

    #[test]
    fn parses_urgency() {
        let p = IntentParser::parse("critical: fix blocking test coverage issue");
        assert_eq!(p.priority, 80);
    }

    #[test]
    fn defaults_to_general() {
        let p = IntentParser::parse("make the system better");
        assert_eq!(p.scope, "general");
    }

    #[test]
    fn caps_title_at_120_chars() {
        let long = "a".repeat(200);
        let p = IntentParser::parse(&long);
        assert!(p.title.len() <= 120);
    }

    #[test]
    fn splits_on_and_connector() {
        let p = IntentParser::parse("reduce memory usage in executor and improve coverage in testing");
        assert_eq!(p.subtasks.len(), 2);
        let caps: Vec<&str> = p.subtasks.iter().map(|s| s.capability.as_str()).collect();
        assert!(caps[0] == "executor" || caps[0] == "memory");
        assert!(caps[1] == "coverage" || caps[1] == "testing");
    }

    #[test]
    fn no_subtasks_for_simple_text() {
        let p = IntentParser::parse("fix executor memory leak");
        assert!(p.subtasks.is_empty());
    }

    #[test]
    fn extracts_sla_ms() {
        let s = subtask_from_clause("fix performance within 500ms");
        assert_eq!(s.sla_ms, Some(500));
    }

    #[test]
    fn extracts_sla_seconds() {
        let s = subtask_from_clause("improve latency under 2s");
        assert_eq!(s.sla_ms, Some(2000));
    }

    #[test]
    fn extracts_version_hint() {
        let s = subtask_from_clause("upgrade executor to v2.1");
        assert_eq!(s.version_hint.as_deref(), Some("v2.1"));
    }
}
