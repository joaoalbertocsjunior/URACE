/// Shared text-extraction utilities used by `IntentParser` and `OutcomeMiner`.
///
/// Centralises scope keyword matching and title truncation so both modules
/// stay in sync without copy-pasting the keyword table.

pub const MAX_TITLE_LEN: usize = 120;

/// Scope keywords: `(scope_name, [keyword, ...])`.
///
/// Superset of both IntentParser and OutcomeMiner tables (OutcomeMiner adds "cache").
pub const KNOWN_SCOPES: &[(&str, &[&str])] = &[
    ("executor", &["executor", "execution", "runner", "execute"]),
    (
        "coverage",
        &["coverage", "test coverage", "uncovered", "untested"],
    ),
    (
        "performance",
        &[
            "performance",
            "latency",
            "throughput",
            "slow",
            "speed",
            "fast",
        ],
    ),
    (
        "memory",
        &["memory", "heap", "allocation", "leak", "oom", "ram"],
    ),
    (
        "cost",
        &["cost", "spend", "savings", "ucr", "budget", "expensive"],
    ),
    (
        "security",
        &[
            "security",
            "auth",
            "vulnerability",
            "cve",
            "exploit",
            "permission",
        ],
    ),
    (
        "documentation",
        &["documentation", "docs", "readme", "comment", "explain"],
    ),
    (
        "testing",
        &["testing", "test", "spec", "assertion", "fixture"],
    ),
    ("cache", &["cache", "ttl", "evict", "hit rate"]),
    (
        "pricing",
        &[
            "fair quote",
            "fairquote",
            "borrow quote",
            "borrow price",
            "quote borrow",
            "price borrow",
            "price feature",
            "parity",
            "pricing",
        ],
    ),
];

/// Return the best-matching scope for `lower` (already lowercased) or `"general"`.
pub fn scope_for(lower: &str) -> String {
    KNOWN_SCOPES
        .iter()
        .find(|(_, keywords)| keywords.iter().any(|kw| lower.contains(kw)))
        .map(|(scope, _)| scope.to_string())
        .unwrap_or_else(|| "general".to_owned())
}

/// Truncate `text` to at most `MAX_TITLE_LEN` characters, trimming trailing whitespace.
pub fn truncate_title(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() > MAX_TITLE_LEN {
        trimmed[..MAX_TITLE_LEN].trim_end().to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_matches_executor() {
        assert_eq!(scope_for("fix executor memory leak"), "executor");
    }

    #[test]
    fn scope_falls_back_to_general() {
        assert_eq!(scope_for("make things nicer"), "general");
    }

    #[test]
    fn scope_matches_cache() {
        assert_eq!(scope_for("improve cache hit rate"), "cache");
    }

    #[test]
    fn scope_matches_pricing() {
        assert_eq!(scope_for("quote borrow for feature x"), "pricing");
        assert_eq!(scope_for("get a fair quote on this"), "pricing");
        assert_eq!(scope_for("parity check the borrow price"), "pricing");
    }

    #[test]
    fn truncate_at_120() {
        let long = "a".repeat(200);
        assert_eq!(truncate_title(&long).len(), MAX_TITLE_LEN);
    }

    #[test]
    fn truncate_short_unchanged() {
        let short = "fix memory leak";
        assert_eq!(truncate_title(short), short);
    }
}
