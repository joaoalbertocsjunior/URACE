//! Phase 0d.3 — `GoalSpec` JSON schema + strict validator.
//!
//! A [`GoalSpec`] is the deterministic, authority-ready shape of a parsed
//! freeform intent. The spec:
//!   * Pins the catalog version via `catalog_hash` so a prompt never resolves
//!     against a stale verb table.
//!   * Pins the verb via a typed [`VerbId`] — unknown verbs cannot leak in.
//!   * Carries bounded, structured arguments; the validator caps key count,
//!     nesting depth, and byte size.
//!   * Requires a non-empty confirmation token on write-class verbs.
//!   * Carries `(nonce, epoch)` so the IntentLedger (0d.9) can dedup replays.
//!
//! Fail-closed: `GoalSpec::validate` returns a typed [`GoalSpecError`] on any
//! structural or policy violation. There is no silent coercion path.

use crate::verb_catalog::{
    catalog_v1_hash, spec as v1_spec, ExtensionRegistry, VerbClass, VerbId, VerbSpecOwned,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Current schema version. Incremented by major schema bump (field remove /
/// semantics change). Minor additions use optional fields + backward-compat
/// deserialization.
pub const GOAL_SPEC_VERSION: u32 = 1;

/// Byte caps — kept here as the single source of truth for 0d.3 limits.
pub const MAX_TITLE_LEN: usize = 256;
pub const MAX_SCOPE_LEN: usize = 128;
pub const MAX_REASON_LEN: usize = 2048;
pub const MAX_ARGS_COUNT: usize = 32;
pub const MAX_ARGS_DEPTH: usize = 4;
pub const MAX_ARGS_SERIALIZED_BYTES: usize = 8 * 1024;
pub const MAX_CONFIRM_TOKEN_LEN: usize = 256;

/// Deterministic, authority-ready goal spec. Strict `deny_unknown_fields` so
/// typos surface instead of silently dropping.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GoalSpec {
    pub goal_spec_version: u32,
    pub catalog_hash: String,
    pub verb: VerbId,
    pub scope: String,
    pub title: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub args: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub confirm_token: Option<String>,
    pub nonce: String,
    pub epoch: u64,
}

/// Typed validation errors.
#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum GoalSpecError {
    #[error("unsupported goal_spec_version {got} (expected {expected})")]
    UnsupportedVersion { got: u32, expected: u32 },
    #[error("catalog_hash mismatch: spec={spec}, runtime={runtime}")]
    CatalogHashMismatch { spec: String, runtime: String },
    #[error("unknown verb: {0:?}")]
    UnknownVerb(VerbId),
    #[error("verb is blocked from freeform pipeline: {0:?}")]
    VerbBlockedFromFreeform(VerbId),
    #[error("verb requires a non-empty confirm_token")]
    MissingConfirmToken,
    #[error("confirm_token exceeds max length {max}")]
    ConfirmTokenTooLong { max: usize },
    #[error("scope is empty or whitespace-only")]
    EmptyScope,
    #[error("scope exceeds max length {max}")]
    ScopeTooLong { max: usize },
    #[error("title is empty or whitespace-only")]
    EmptyTitle,
    #[error("title exceeds max length {max}")]
    TitleTooLong { max: usize },
    #[error("reason exceeds max length {max}")]
    ReasonTooLong { max: usize },
    #[error("args contains {got} entries (max {max})")]
    TooManyArgs { got: usize, max: usize },
    #[error("args nesting exceeds depth {max}")]
    ArgsTooDeep { max: usize },
    #[error("args serialized size {got} exceeds {max}")]
    ArgsTooLarge { got: usize, max: usize },
    #[error("args key '{0}' is empty or contains control characters")]
    ArgsKeyInvalid(String),
    #[error("nonce must decode to exactly 16 bytes (hex)")]
    InvalidNonce,
    #[error("JSON parse error: {0}")]
    InvalidJson(String),
}

/// Parse a GoalSpec from a JSON byte slice. Rejects unknown fields.
pub fn parse(bytes: &[u8]) -> Result<GoalSpec, GoalSpecError> {
    serde_json::from_slice::<GoalSpec>(bytes)
        .map_err(|e| GoalSpecError::InvalidJson(e.to_string()))
}

/// Serialize a GoalSpec deterministically. BTreeMap ensures canonical key
/// ordering, so `hash(parse(serialize(x))) == hash(x)` for valid inputs.
pub fn serialize(spec: &GoalSpec) -> Result<String, GoalSpecError> {
    serde_json::to_string(spec).map_err(|e| GoalSpecError::InvalidJson(e.to_string()))
}

/// Resolution result when a verb lookup needs to consult both v1 + extensions.
#[derive(Debug, Clone)]
pub enum ResolvedVerb {
    V1 {
        class: VerbClass,
        requires_confirm: bool,
        blocked_from_freeform: bool,
    },
    Extension(VerbSpecOwned),
}

fn resolve_verb(
    id: VerbId,
    registry: Option<&ExtensionRegistry>,
) -> Option<ResolvedVerb> {
    if let Some(s) = v1_spec(id) {
        return Some(ResolvedVerb::V1 {
            class: s.class,
            requires_confirm: s.requires_confirm,
            blocked_from_freeform: s.blocked_from_freeform,
        });
    }
    let reg = registry?;
    let spec = reg.lookup(id)?;
    Some(ResolvedVerb::Extension(spec))
}

/// Validate a GoalSpec against the runtime catalog. Fail-closed on every
/// structural or policy violation.
///
/// `registry` is the governance-gated extension registry (may be `None` if
/// extensions are not enabled on this runtime).
pub fn validate(
    goal: &GoalSpec,
    registry: Option<&ExtensionRegistry>,
) -> Result<(), GoalSpecError> {
    // ── Version + catalog hash ────────────────────────────────────────────
    if goal.goal_spec_version != GOAL_SPEC_VERSION {
        return Err(GoalSpecError::UnsupportedVersion {
            got: goal.goal_spec_version,
            expected: GOAL_SPEC_VERSION,
        });
    }
    let runtime_hash = hex::encode(catalog_v1_hash());
    if goal.catalog_hash != runtime_hash {
        return Err(GoalSpecError::CatalogHashMismatch {
            spec: goal.catalog_hash.clone(),
            runtime: runtime_hash,
        });
    }

    // ── Verb resolution + freeform block ──────────────────────────────────
    let resolved = resolve_verb(goal.verb, registry)
        .ok_or(GoalSpecError::UnknownVerb(goal.verb))?;
    let (class, requires_confirm, blocked) = match resolved {
        ResolvedVerb::V1 {
            class,
            requires_confirm,
            blocked_from_freeform,
        } => (class, requires_confirm, blocked_from_freeform),
        ResolvedVerb::Extension(s) => {
            (s.class, s.requires_confirm, s.blocked_from_freeform)
        }
    };
    if blocked {
        return Err(GoalSpecError::VerbBlockedFromFreeform(goal.verb));
    }

    // ── Confirm token policy ──────────────────────────────────────────────
    let is_write = matches!(
        class,
        VerbClass::WriteReversible | VerbClass::WriteIrreversible
    );
    if (requires_confirm || is_write)
        && goal
            .confirm_token
            .as_deref()
            .map(|t| t.trim().is_empty())
            .unwrap_or(true)
    {
        return Err(GoalSpecError::MissingConfirmToken);
    }
    if let Some(t) = &goal.confirm_token {
        if t.len() > MAX_CONFIRM_TOKEN_LEN {
            return Err(GoalSpecError::ConfirmTokenTooLong {
                max: MAX_CONFIRM_TOKEN_LEN,
            });
        }
    }

    // ── Scope ─────────────────────────────────────────────────────────────
    if goal.scope.trim().is_empty() {
        return Err(GoalSpecError::EmptyScope);
    }
    if goal.scope.len() > MAX_SCOPE_LEN {
        return Err(GoalSpecError::ScopeTooLong {
            max: MAX_SCOPE_LEN,
        });
    }

    // ── Title ─────────────────────────────────────────────────────────────
    if goal.title.trim().is_empty() {
        return Err(GoalSpecError::EmptyTitle);
    }
    if goal.title.len() > MAX_TITLE_LEN {
        return Err(GoalSpecError::TitleTooLong {
            max: MAX_TITLE_LEN,
        });
    }

    // ── Reason ────────────────────────────────────────────────────────────
    if let Some(r) = &goal.reason {
        if r.len() > MAX_REASON_LEN {
            return Err(GoalSpecError::ReasonTooLong {
                max: MAX_REASON_LEN,
            });
        }
    }

    // ── Args — count, byte size, depth, key sanity ────────────────────────
    if goal.args.len() > MAX_ARGS_COUNT {
        return Err(GoalSpecError::TooManyArgs {
            got: goal.args.len(),
            max: MAX_ARGS_COUNT,
        });
    }
    for key in goal.args.keys() {
        if key.trim().is_empty() || key.chars().any(|c| c.is_control()) {
            return Err(GoalSpecError::ArgsKeyInvalid(key.clone()));
        }
    }
    let serialized_args =
        serde_json::to_string(&goal.args).map_err(|e| GoalSpecError::InvalidJson(e.to_string()))?;
    if serialized_args.len() > MAX_ARGS_SERIALIZED_BYTES {
        return Err(GoalSpecError::ArgsTooLarge {
            got: serialized_args.len(),
            max: MAX_ARGS_SERIALIZED_BYTES,
        });
    }
    for v in goal.args.values() {
        if json_depth(v) > MAX_ARGS_DEPTH {
            return Err(GoalSpecError::ArgsTooDeep {
                max: MAX_ARGS_DEPTH,
            });
        }
    }

    // ── Nonce ─────────────────────────────────────────────────────────────
    let raw = hex::decode(&goal.nonce).map_err(|_| GoalSpecError::InvalidNonce)?;
    if raw.len() != 16 {
        return Err(GoalSpecError::InvalidNonce);
    }

    Ok(())
}

fn json_depth(v: &serde_json::Value) -> usize {
    match v {
        serde_json::Value::Object(m) => {
            1 + m.values().map(json_depth).max().unwrap_or(0)
        }
        serde_json::Value::Array(a) => 1 + a.iter().map(json_depth).max().unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn good_spec(verb: VerbId) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "do the thing".into(),
            reason: Some("user asked".into()),
            args: BTreeMap::new(),
            confirm_token: Some("tok-abc".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 42,
        }
    }

    #[test]
    fn valid_read_verb_admits_without_confirm() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.confirm_token = None;
        validate(&s, None).expect("read verb admits");
    }

    #[test]
    fn write_verb_requires_confirm_token() {
        let mut s = good_spec(VerbId::LedgerTokenMint);
        s.confirm_token = None;
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::MissingConfirmToken);
    }

    #[test]
    fn blocked_verb_rejected() {
        let s = good_spec(VerbId::UpgradeActivateUpgrade);
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::VerbBlockedFromFreeform(_)));
    }

    #[test]
    fn unknown_extension_verb_rejected() {
        // Extension id 99 without a registry → UnknownVerb.
        let s = good_spec(VerbId::Extension(99));
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::UnknownVerb(_)));
    }

    #[test]
    fn catalog_hash_mismatch_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.catalog_hash = "deadbeef".into();
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::CatalogHashMismatch { .. }));
    }

    #[test]
    fn empty_title_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.title = "   ".into();
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::EmptyTitle);
    }

    #[test]
    fn oversized_title_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.title = "a".repeat(MAX_TITLE_LEN + 1);
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::TitleTooLong { max: MAX_TITLE_LEN });
    }

    #[test]
    fn empty_scope_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.scope = "".into();
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::EmptyScope);
    }

    #[test]
    fn invalid_nonce_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.nonce = "zz".into();
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::InvalidNonce);
    }

    #[test]
    fn short_nonce_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.nonce = hex::encode([0u8; 8]);
        let e = validate(&s, None).unwrap_err();
        assert_eq!(e, GoalSpecError::InvalidNonce);
    }

    #[test]
    fn too_many_args_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        for i in 0..(MAX_ARGS_COUNT + 1) {
            s.args.insert(format!("k{i}"), json!(i));
        }
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::TooManyArgs { .. }));
    }

    #[test]
    fn deep_args_rejected() {
        let mut deep = json!("leaf");
        for _ in 0..(MAX_ARGS_DEPTH + 2) {
            deep = json!({ "nest": deep });
        }
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.args.insert("deep".into(), deep);
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::ArgsTooDeep { .. }));
    }

    #[test]
    fn empty_arg_key_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.args.insert("   ".into(), json!(1));
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::ArgsKeyInvalid(_)));
    }

    #[test]
    fn unknown_field_rejected_at_parse() {
        let json = r#"{
            "goal_spec_version": 1,
            "catalog_hash": "x",
            "verb": "AuthorityResolve",
            "scope": "s",
            "title": "t",
            "nonce": "0011",
            "epoch": 1,
            "SURPRISE": "yes"
        }"#;
        let err = parse(json.as_bytes()).unwrap_err();
        assert!(matches!(err, GoalSpecError::InvalidJson(_)));
    }

    #[test]
    fn roundtrip_preserves_canonical_form() {
        let s = good_spec(VerbId::AuthorityResolve);
        let ser = serialize(&s).unwrap();
        let back = parse(ser.as_bytes()).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn version_mismatch_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.goal_spec_version = GOAL_SPEC_VERSION + 1;
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::UnsupportedVersion { .. }));
    }

    #[test]
    fn args_binary_blob_rejected_when_oversized() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        let blob = "A".repeat(MAX_ARGS_SERIALIZED_BYTES);
        s.args.insert("blob".into(), json!(blob));
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::ArgsTooLarge { .. }));
    }

    #[test]
    fn reason_oversize_rejected() {
        let mut s = good_spec(VerbId::AuthorityResolve);
        s.reason = Some("x".repeat(MAX_REASON_LEN + 1));
        let e = validate(&s, None).unwrap_err();
        assert!(matches!(e, GoalSpecError::ReasonTooLong { .. }));
    }
}
