//! H2 — Executor routing: main, fallback chain, per-task preferred.
//!
//! Given an `ExecutorRosterConfig` and a `RoutingPreferences`, returns an
//! ordered list of executor ids the caller should try. The caller owns
//! actual dispatch and failure classification; this module only answers
//! "what order".
//!
//! Resolution precedence (first match wins; subsequent occurrences are
//! deduplicated):
//!   1. `preferred_id` — if present and resolves to an *enabled* entry.
//!   2. `preferred_tag` — all enabled entries carrying the tag, in
//!      declared order.
//!   3. `main_tag` tier — all enabled entries carrying the main tag
//!      (conventionally `"main"`), in declared order.
//!   4. `fallback_tag` tier — same, conventionally `"fallback"`.
//!
//! Pure-policy: no I/O, no side effects. Deterministic given inputs.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::executor_roster::ExecutorRosterConfig;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingPreferences {
    /// Caller's hard preference for a specific entry id. Ignored if the
    /// entry is missing or disabled.
    pub preferred_id: Option<String>,
    /// Caller's preference for any enabled entry in this tag bucket.
    pub preferred_tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoutingDecision {
    /// Ordered list of executor ids to try. First is primary; rest is
    /// fallback chain.
    Sequence(Vec<String>),
    /// No enabled executor matched the preferences or the tiers.
    NoExecutor,
}

pub const DEFAULT_MAIN_TAG: &str = "main";
pub const DEFAULT_FALLBACK_TAG: &str = "fallback";

/// Plan a routing sequence.
pub fn plan_route(
    roster: &ExecutorRosterConfig,
    prefs: &RoutingPreferences,
    main_tag: &str,
    fallback_tag: &str,
) -> RoutingDecision {
    let mut order: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let push = |id: &str, order: &mut Vec<String>, seen: &mut BTreeSet<String>| {
        if seen.insert(id.to_owned()) {
            order.push(id.to_owned());
        }
    };

    // 1. preferred_id — must resolve to an enabled entry.
    if let Some(ref pid) = prefs.preferred_id {
        if let Some(e) = roster.find(pid) {
            if e.enabled {
                push(&e.id, &mut order, &mut seen);
            }
        }
    }

    // 2. preferred_tag — all enabled entries, declared order.
    if let Some(ref tag) = prefs.preferred_tag {
        for e in roster.enabled_by_tag(tag) {
            push(&e.id, &mut order, &mut seen);
        }
    }

    // 3. main_tag tier.
    for e in roster.enabled_by_tag(main_tag) {
        push(&e.id, &mut order, &mut seen);
    }

    // 4. fallback_tag tier.
    for e in roster.enabled_by_tag(fallback_tag) {
        push(&e.id, &mut order, &mut seen);
    }

    if order.is_empty() {
        RoutingDecision::NoExecutor
    } else {
        RoutingDecision::Sequence(order)
    }
}

/// Convenience over `plan_route` with the conventional tag names.
pub fn plan_route_default(
    roster: &ExecutorRosterConfig,
    prefs: &RoutingPreferences,
) -> RoutingDecision {
    plan_route(roster, prefs, DEFAULT_MAIN_TAG, DEFAULT_FALLBACK_TAG)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_roster::ExecutorEntry;

    fn entry(id: &str, enabled: bool, tags: &[&str]) -> ExecutorEntry {
        ExecutorEntry {
            id: id.into(),
            adapter: "claude-cli".into(),
            enabled,
            role_tags: tags.iter().map(|s| (*s).into()).collect(),
            ..Default::default()
        }
    }

    fn roster(entries: Vec<ExecutorEntry>) -> ExecutorRosterConfig {
        ExecutorRosterConfig { entries }
    }

    #[test]
    fn h2_main_then_fallback_ordered() {
        let r = roster(vec![
            entry("a", true, &["fallback"]),
            entry("b", true, &["main"]),
            entry("c", true, &["fallback"]),
        ]);
        match plan_route_default(&r, &RoutingPreferences::default()) {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["b", "a", "c"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_preferred_id_jumps_to_front() {
        let r = roster(vec![
            entry("a", true, &["main"]),
            entry("b", true, &["main"]),
            entry("c", true, &["fallback"]),
        ]);
        let prefs = RoutingPreferences {
            preferred_id: Some("c".into()),
            preferred_tag: None,
        };
        match plan_route_default(&r, &prefs) {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["c", "a", "b"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_preferred_id_disabled_is_ignored() {
        let r = roster(vec![
            entry("a", true, &["main"]),
            entry("b", false, &["main"]),
        ]);
        let prefs = RoutingPreferences {
            preferred_id: Some("b".into()),
            preferred_tag: None,
        };
        match plan_route_default(&r, &prefs) {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["a"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_preferred_tag_batch_before_tiers() {
        let r = roster(vec![
            entry("m1", true, &["main"]),
            entry("f1", true, &["fallback"]),
            entry("fast1", true, &["fast"]),
            entry("fast2", true, &["fast"]),
        ]);
        let prefs = RoutingPreferences {
            preferred_id: None,
            preferred_tag: Some("fast".into()),
        };
        match plan_route_default(&r, &prefs) {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["fast1", "fast2", "m1", "f1"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_no_enabled_yields_no_executor() {
        let r = roster(vec![entry("a", false, &["main"])]);
        assert!(matches!(
            plan_route_default(&r, &RoutingPreferences::default()),
            RoutingDecision::NoExecutor
        ));
    }

    #[test]
    fn h2_empty_roster_yields_no_executor() {
        let r = roster(vec![]);
        assert!(matches!(
            plan_route_default(&r, &RoutingPreferences::default()),
            RoutingDecision::NoExecutor
        ));
    }

    #[test]
    fn h2_duplicate_tags_deduplicated_in_sequence() {
        let r = roster(vec![
            entry("a", true, &["main", "fallback"]),
            entry("b", true, &["fallback"]),
        ]);
        match plan_route_default(&r, &RoutingPreferences::default()) {
            RoutingDecision::Sequence(ids) => {
                // `a` is in both tiers but appears only once.
                assert_eq!(ids, vec!["a", "b"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_custom_tag_names_honored() {
        let r = roster(vec![
            entry("x", true, &["primary"]),
            entry("y", true, &["backup"]),
        ]);
        match plan_route(&r, &RoutingPreferences::default(), "primary", "backup") {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["x", "y"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_preferred_id_wins_over_preferred_tag() {
        let r = roster(vec![
            entry("a", true, &["fast"]),
            entry("b", true, &["fast"]),
            entry("c", true, &["main"]),
        ]);
        let prefs = RoutingPreferences {
            preferred_id: Some("b".into()),
            preferred_tag: Some("fast".into()),
        };
        match plan_route_default(&r, &prefs) {
            RoutingDecision::Sequence(ids) => {
                // b (preferred_id) first, then a (fast), then c (main).
                assert_eq!(ids, vec!["b", "a", "c"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_missing_preferred_id_falls_through() {
        let r = roster(vec![entry("a", true, &["main"])]);
        let prefs = RoutingPreferences {
            preferred_id: Some("ghost".into()),
            preferred_tag: None,
        };
        match plan_route_default(&r, &prefs) {
            RoutingDecision::Sequence(ids) => {
                assert_eq!(ids, vec!["a"]);
            }
            _ => panic!("expected Sequence"),
        }
    }

    #[test]
    fn h2_untagged_enabled_still_invisible_without_tier_match() {
        // Entry enabled but carries no routing tag → not reachable by
        // tier-only resolution. Caller must either tag it or request it
        // by id.
        let r = roster(vec![entry("a", true, &[])]);
        assert!(matches!(
            plan_route_default(&r, &RoutingPreferences::default()),
            RoutingDecision::NoExecutor
        ));
    }

    #[test]
    fn h2_serde_roundtrip_decision() {
        let d = RoutingDecision::Sequence(vec!["a".into(), "b".into()]);
        let json = serde_json::to_string(&d).unwrap();
        let back: RoutingDecision = serde_json::from_str(&json).unwrap();
        assert_eq!(back, d);
    }
}
