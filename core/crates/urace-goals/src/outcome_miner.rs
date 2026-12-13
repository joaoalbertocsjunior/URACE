//! Scan executor output for improvement hints and produce goal suggestions.
//!
//! No LLM — pattern matching only. Patterns signal that the executor noticed
//! something worth following up on; URACE turns those signals into low-priority
//! goals, §62z-gated before insertion.

use std::sync::OnceLock;

/// A candidate goal extracted from executor output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalSuggestion {
    /// Title derived from the matched sentence (trimmed, max 120 chars).
    pub title: String,
    /// Scope keyword-matched from the sentence; `"general"` when none match.
    pub scope: String,
}

/// Trigger phrases that indicate an improvement hint in executor output.
const HINT_PATTERNS: &[&str] = &[
    "could improve",
    "consider",
    "todo",
    "bottleneck",
    "slow",
    "should fix",
    "needs improvement",
    "worth investigating",
    "might want to",
    "would benefit",
];

static KNOWN_SCOPES: OnceLock<Vec<(&'static str, Vec<&'static str>)>> = OnceLock::new();

fn known_scopes() -> &'static Vec<(&'static str, Vec<&'static str>)> {
    KNOWN_SCOPES.get_or_init(|| {
        vec![
            ("executor",      vec!["executor", "execution", "runner"]),
            ("coverage",      vec!["coverage", "uncovered", "untested"]),
            ("performance",   vec!["performance", "latency", "throughput", "slow", "speed"]),
            ("memory",        vec!["memory", "heap", "allocation", "leak", "oom"]),
            ("cost",          vec!["cost", "spend", "savings", "budget"]),
            ("security",      vec!["security", "auth", "vulnerability", "permission"]),
            ("documentation", vec!["documentation", "docs", "readme", "comment"]),
            ("testing",       vec!["testing", "test", "spec", "assertion"]),
            ("cache",         vec!["cache", "ttl", "evict", "hit rate"]),
        ]
    })
}

fn scope_for(lower: &str) -> String {
    known_scopes()
        .iter()
        .find(|(_, kws)| kws.iter().any(|kw| lower.contains(kw)))
        .map(|(s, _)| s.to_string())
        .unwrap_or_else(|| "general".to_owned())
}

/// Stateless miner.
pub struct OutcomeMiner;

impl OutcomeMiner {
    /// Scan `output` for improvement hints and return one `GoalSuggestion` per hit.
    ///
    /// Each sentence containing a hint phrase produces one suggestion. Duplicate
    /// sentences are deduplicated. Empty or whitespace-only output returns empty vec.
    pub fn mine(output: &str) -> Vec<GoalSuggestion> {
        if output.trim().is_empty() {
            return vec![];
        }

        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut suggestions = Vec::new();

        for sentence in split_sentences(output) {
            let lower = sentence.to_lowercase();
            if !HINT_PATTERNS.iter().any(|pat| lower.contains(pat)) {
                continue;
            }
            let title = if sentence.len() > 120 {
                sentence[..120].trim_end().to_owned()
            } else {
                sentence.trim().to_owned()
            };
            if title.is_empty() || seen.contains(&title) {
                continue;
            }
            seen.insert(title.clone());
            let scope = scope_for(&lower);
            suggestions.push(GoalSuggestion { title, scope });
        }

        suggestions
    }
}

/// Split text into sentences on `.`, `!`, `?`, and newlines.
fn split_sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| c == '.' || c == '!' || c == '?' || c == '\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mines_consider_hint() {
        let out = "consider reducing cache TTL to improve latency";
        let hints = OutcomeMiner::mine(out);
        assert_eq!(hints.len(), 1);
        assert!(hints[0].title.contains("consider"));
        assert!(hints[0].scope == "cache" || hints[0].scope == "performance");
    }

    #[test]
    fn empty_output_returns_empty() {
        assert!(OutcomeMiner::mine("").is_empty());
        assert!(OutcomeMiner::mine("   ").is_empty());
    }

    #[test]
    fn deduplicates_repeated_sentences() {
        let out = "TODO: fix memory leak\nTODO: fix memory leak";
        let hints = OutcomeMiner::mine(out);
        assert_eq!(hints.len(), 1);
    }

    #[test]
    fn no_hints_in_clean_output() {
        let out = "Build succeeded. All tests passed. Coverage at 95%.";
        assert!(OutcomeMiner::mine(out).is_empty());
    }
}
