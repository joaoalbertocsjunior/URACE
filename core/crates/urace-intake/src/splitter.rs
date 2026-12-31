//! Phase 0d.6 — IntentSplitter (multi-goal + scope-straddle detection).
//!
//! A freeform prompt may encode multiple goals ("mint 100 UCR then settle on
//! Lightning"). The splitter breaks the prompt into fragments, hands each
//! fragment to a pluggable [`FragmentParser`], and surfaces:
//!
//! * `intents` — one [`CandidateIntent`] per successfully parsed fragment
//! * `scope_straddle` — whether the fragments touch two or more scopes
//! * `conflicting_writes` — whether two write-class verbs target the same
//!   scope (which the scheduler must either serialise or reject)
//! * `parse_errors` — per-fragment parse failures, kept so the dispatcher
//!   can disambiguate rather than silently drop
//!
//! Fail-closed: a split with zero successfully parsed fragments returns
//! `SplitError::NoParsableFragments`.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Fragment separators the splitter recognises. The order is normative — the
/// splitter tries them in sequence so "then" wins over "and" when both match.
const SEPARATORS: &[&str] = &[
    "\n",
    "; ",
    ";",
    " then ",
    " and then ",
    " next, ",
    " after that, ",
    " afterwards, ",
];

/// One parsed intent from a fragment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CandidateIntent {
    pub goal_spec: GoalSpec,
    /// Byte span `[start, end)` in the original prompt.
    pub start: usize,
    pub end: usize,
}

/// Split outcome.
#[derive(Debug, Clone)]
pub struct SplitPlan {
    pub intents: Vec<CandidateIntent>,
    pub scope_straddle: bool,
    pub conflicting_writes: bool,
    pub parse_errors: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum SplitError {
    #[error("no fragments parsed cleanly from prompt")]
    NoParsableFragments,
    #[error("prompt is empty after normalisation")]
    EmptyPrompt,
}

/// Fragment parser contract. Implementations convert a single text fragment
/// into a [`GoalSpec`] or an error message. Must be deterministic.
pub trait FragmentParser {
    fn parse(&self, fragment: &str) -> Result<GoalSpec, String>;
}

/// Reference parser accepting a tiny declarative micro-syntax:
///
/// ```text
/// verb=<VerbIdName>| scope=<scope>| title=<title>[| reason=<reason>]
/// [| confirm_token=<tok>][| nonce=<16-hex-bytes>][| epoch=<n>]
/// ```
///
/// The pipe `|` is used instead of `;` so the splitter's `; ` separator
/// does not shred a single fragment into parts.
///
/// Suitable for unit + conformance tests. Production will replace this with a
/// model-backed parser whose output is still a valid [`GoalSpec`].
#[derive(Debug, Default, Clone)]
pub struct DeclarativeFragmentParser;

impl FragmentParser for DeclarativeFragmentParser {
    fn parse(&self, fragment: &str) -> Result<GoalSpec, String> {
        use crate::goal_spec::GOAL_SPEC_VERSION;
        use crate::verb_catalog::{catalog_v1_hash, VerbId};

        let mut map: BTreeMap<&str, &str> = BTreeMap::new();
        for part in fragment.split('|') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (k, v) = part
                .split_once('=')
                .ok_or_else(|| format!("fragment segment '{part}' not in key=value form"))?;
            map.insert(k.trim(), v.trim());
        }

        let verb_name = map
            .get("verb")
            .ok_or_else(|| "missing 'verb' key".to_string())?;
        let verb = match *verb_name {
            "AuthorityResolve" => VerbId::AuthorityResolve,
            "AuthorityResolveWithBudget" => VerbId::AuthorityResolveWithBudget,
            "LedgerTokenMint" => VerbId::LedgerTokenMint,
            "LedgerTokenBurn" => VerbId::LedgerTokenBurn,
            "LedgerTokenTransfer" => VerbId::LedgerTokenTransfer,
            "SettlementWithdrawToEvm" => VerbId::SettlementWithdrawToEvm,
            "SettlementWithdrawToLightning" => VerbId::SettlementWithdrawToLightning,
            "ExchangeFeatureRegistryRegister" => VerbId::ExchangeFeatureRegistryRegister,
            "WorkMarketPostTask" => VerbId::WorkMarketPostTask,
            "GovernanceEscrowLock" => VerbId::GovernanceEscrowLock,
            other => return Err(format!("unknown verb '{other}'")),
        };
        let scope = map
            .get("scope")
            .ok_or_else(|| "missing 'scope' key".to_string())?;
        let title = map
            .get("title")
            .ok_or_else(|| "missing 'title' key".to_string())?;
        let reason = map.get("reason").map(|s| s.to_string());
        let confirm = map.get("confirm_token").map(|s| s.to_string());
        let nonce = map
            .get("nonce")
            .map(|s| s.to_string())
            .unwrap_or_else(|| hex::encode([1u8; 16]));
        let epoch = map
            .get("epoch")
            .map(|s| s.parse::<u64>().unwrap_or(0))
            .unwrap_or(0);

        Ok(GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: scope.to_string(),
            title: title.to_string(),
            reason,
            args: BTreeMap::new(),
            confirm_token: confirm,
            nonce,
            epoch,
        })
    }
}

/// Core splitter. Normalises the prompt, splits on known separators, and
/// hands each fragment to the parser.
pub fn split_prompt<P: FragmentParser>(
    prompt: &str,
    parser: &P,
) -> Result<SplitPlan, SplitError> {
    let norm = prompt.trim();
    if norm.is_empty() {
        return Err(SplitError::EmptyPrompt);
    }

    let fragments = split_on_separators(norm);
    let mut intents = Vec::new();
    let mut parse_errors: BTreeMap<String, String> = BTreeMap::new();
    for (span_start, frag) in &fragments {
        let f = frag.trim();
        if f.is_empty() {
            continue;
        }
        match parser.parse(f) {
            Ok(spec) => {
                intents.push(CandidateIntent {
                    goal_spec: spec,
                    start: *span_start,
                    end: *span_start + f.len(),
                });
            }
            Err(e) => {
                parse_errors.insert(f.to_string(), e);
            }
        }
    }

    if intents.is_empty() {
        return Err(SplitError::NoParsableFragments);
    }

    let scopes: BTreeSet<_> = intents
        .iter()
        .map(|c| c.goal_spec.scope.clone())
        .collect();
    let scope_straddle = scopes.len() > 1;

    let mut writes_by_scope: BTreeMap<String, usize> = BTreeMap::new();
    for c in &intents {
        let class = v1_spec(c.goal_spec.verb).map(|s| s.class);
        if matches!(
            class,
            Some(VerbClass::WriteReversible) | Some(VerbClass::WriteIrreversible)
        ) {
            *writes_by_scope
                .entry(c.goal_spec.scope.clone())
                .or_insert(0) += 1;
        }
    }
    let conflicting_writes = writes_by_scope.values().any(|n| *n > 1);

    Ok(SplitPlan {
        intents,
        scope_straddle,
        conflicting_writes,
        parse_errors,
    })
}

fn split_on_separators(s: &str) -> Vec<(usize, String)> {
    // Walk the string tracking byte offsets. Try each separator at each
    // position; take the earliest hit so " then " doesn't eat " and then ".
    let bytes = s.as_bytes();
    let mut fragments = Vec::new();
    let mut i = 0;
    let mut frag_start = 0;
    let mut current = String::new();
    while i < bytes.len() {
        let rest = &s[i..];
        let mut matched: Option<usize> = None;
        for sep in SEPARATORS {
            if rest.starts_with(sep) {
                matched = Some(sep.len());
                break;
            }
        }
        if let Some(sep_len) = matched {
            fragments.push((frag_start, std::mem::take(&mut current)));
            i += sep_len;
            frag_start = i;
        } else {
            let ch_end = next_char_boundary(bytes, i);
            current.push_str(&s[i..ch_end]);
            i = ch_end;
        }
    }
    if !current.is_empty() {
        fragments.push((frag_start, current));
    }
    fragments
}

fn next_char_boundary(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < bytes.len() && (bytes[j] & 0xC0) == 0x80 {
        j += 1;
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frag(verb: &str, scope: &str, title: &str) -> String {
        format!("verb={verb}| scope={scope}| title={title}| confirm_token=t")
    }

    #[test]
    fn single_fragment_no_straddle() {
        let p = frag("AuthorityResolve", "implementation", "t");
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert_eq!(plan.intents.len(), 1);
        assert!(!plan.scope_straddle);
        assert!(!plan.conflicting_writes);
    }

    #[test]
    fn two_fragments_then_separator() {
        let p = format!(
            "{} then {}",
            frag("AuthorityResolve", "implementation", "a"),
            frag("LedgerTokenMint", "implementation", "b"),
        );
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert_eq!(plan.intents.len(), 2);
    }

    #[test]
    fn scope_straddle_detected() {
        let p = format!(
            "{}\n{}",
            frag("AuthorityResolve", "implementation", "a"),
            frag("SettlementWithdrawToEvm", "settlement", "b"),
        );
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert!(plan.scope_straddle);
    }

    #[test]
    fn conflicting_writes_detected() {
        let p = format!(
            "{}; {}",
            frag("LedgerTokenMint", "implementation", "a"),
            frag("LedgerTokenBurn", "implementation", "b"),
        );
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert!(plan.conflicting_writes);
        assert!(!plan.scope_straddle);
    }

    #[test]
    fn unparsable_fragment_recorded() {
        let p = format!(
            "{}\nnonsense fragment",
            frag("AuthorityResolve", "implementation", "a"),
        );
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert_eq!(plan.intents.len(), 1);
        assert_eq!(plan.parse_errors.len(), 1);
    }

    #[test]
    fn all_fragments_fail_returns_error() {
        let p = "nonsense A; nonsense B";
        let err = split_prompt(p, &DeclarativeFragmentParser).unwrap_err();
        assert_eq!(err, SplitError::NoParsableFragments);
    }

    #[test]
    fn empty_prompt_rejected() {
        let err = split_prompt("   \t\n", &DeclarativeFragmentParser).unwrap_err();
        assert_eq!(err, SplitError::EmptyPrompt);
    }

    #[test]
    fn utf8_fragment_boundaries_preserved() {
        // A UTF-8 string that includes multi-byte chars adjacent to a separator.
        let a = frag("AuthorityResolve", "implementation", "αβγ");
        let b = frag("AuthorityResolve", "implementation", "δεζ");
        let p = format!("{a} then {b}");
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert_eq!(plan.intents.len(), 2);
        // Spans must land on valid UTF-8 boundaries.
        for c in &plan.intents {
            assert!(p.is_char_boundary(c.start));
            assert!(c.end <= p.len());
        }
    }

    #[test]
    fn spans_point_back_into_prompt() {
        let a = frag("AuthorityResolve", "implementation", "a");
        let b = frag("AuthorityResolve", "implementation", "b");
        let p = format!("{a}; {b}");
        let plan = split_prompt(&p, &DeclarativeFragmentParser).unwrap();
        assert_eq!(plan.intents.len(), 2);
        let first = &plan.intents[0];
        let slice = &p[first.start..first.end];
        assert!(slice.contains("title=a"));
    }
}
