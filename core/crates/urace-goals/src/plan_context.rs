//! `urace-goals::plan_context` — explicitly-threaded plan execution context.
//!
//! Glue-plan item **#4**: the single struct carried alongside every plan
//! dispatch so downstream phases (tonic ABI + Rule D in Phase 4, Bridge + Rule
//! E in Phase 6, payout in Phase 7, planner upgrades + Rule C in Phase 8)
//! never reach for globals or re-derive execution parameters from caller
//! state.
//!
//! `PlanContext` carries:
//!   * `plan_id`                — stable identifier bound into every signed
//!                                 artifact over this plan's lifetime.
//!   * [`IntentAnchor`]         — Rule C binding: signer-set threshold, capability
//!                                 allow-list, max capability cap, `plan_id`
//!                                 cross-check (anchor replay across plans fails).
//!   * [`ScopeDimension`]       — bounded (Δv, Δh) deltas enforced by the
//!                                 drift detector; planner cannot exceed.
//!   * [`QualityFloor`]         — monotonic ratchet; attempting to lower
//!                                 fails fail-closed.
//!   * [`AuditMode`]            — executor audit-mode declaration (Rule D).
//!   * `capability_ids`         — subset of the anchor's permitted set, sorted
//!                                 + deduped; enforced ⊆ at build.
//!   * `created_at_epoch`       — epoch of context creation (for freshness
//!                                 checks upstream).
//!
//! Canonical serialization is deterministic (length-prefix), matching the
//! `urace-authority::token` pattern: two [`PlanContext`]s with identical field
//! bytes produce identical canonical bytes → identical SHA-256 digests.
//!
//! All invariants are enforced at construction time via [`PlanContextBuilder`].
//! Direct struct literal construction is prevented by `#[non_exhaustive]`
//! markers on the three nested types; the public API is builder-only.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Wire schema version. Monotonic; bump on breaking change.
pub const PLAN_CONTEXT_VERSION: u32 = 2;

/// Hard cap on permitted capability count under a single `IntentAnchor`.
/// Mitigates Rule C.1 abuse vector (overbroad anchor). Over-cap requests
/// MUST be split across multiple anchors.
pub const MAX_CAPABILITIES_PER_ANCHOR: usize = 32;

/// Hard cap on (Δv, Δh) deltas. Any single plan may not expand scope by more
/// than this across either axis; splits into successive plans otherwise.
pub const MAX_SCOPE_DELTA: u32 = 16;

/// Quality floor spans [0..=10_000] (basis points). Expresses a monotonic
/// quality ratchet; downgrades are rejected at build.
pub const QUALITY_FLOOR_MAX_BPS: u32 = 10_000;

/// Signer threshold must be ≥ this. Prevents 0-of-n anchors.
pub const MIN_SIGNER_THRESHOLD: u32 = 1;

// ─── Audit mode (Rule D) ─────────────────────────────────────────────────────

/// Executor audit mode declared for this plan.
///
/// Rule D: executors admitted into the pool must demonstrate every mode they
/// claim in `ProfileRegistry`; mismatch → slashing. `PlanContext::audit_mode`
/// is the authoritative value for the router to filter by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditMode {
    /// Routine execution audit; low cost, high throughput.
    Standard,
    /// Pessimist audit — second-model independent re-execution.
    Pessimist,
    /// Adversarial audit — executes in baseline-isolation sandbox, network
    /// disabled. Rule D.2.
    Adversarial,
}

// ─── IntentAnchor (Rule C) ───────────────────────────────────────────────────

/// Plan-bound capability allow-list signed by a k-of-n signer set.
///
/// Rule C invariants enforced at build time (never bypassable):
///   * `plan_id` binds the anchor to exactly one plan (Rule C.3 — anchor
///     replay across plans fails).
///   * `|permitted_capabilities| ≤ MAX_CAPABILITIES_PER_ANCHOR` (Rule C.1).
///   * Wildcard-shaped capability IDs (`"*"`, empty, `"*."` prefix) rejected
///     (Rule C.1).
///   * `signer_threshold ≥ MIN_SIGNER_THRESHOLD`, `≤ signer_count` (Rule C.2).
///   * `permitted_capabilities` is sorted + deduped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct IntentAnchor {
    pub anchor_id: String,
    pub plan_id: String,
    pub permitted_capabilities: Vec<String>,
    pub signer_threshold: u32,
    pub signer_count: u32,
}

/// Build [`IntentAnchor`] values. Direct literal construction is blocked by
/// `#[non_exhaustive]`; use this builder.
pub struct IntentAnchorBuilder {
    anchor_id: Option<String>,
    plan_id: Option<String>,
    permitted_capabilities: Vec<String>,
    signer_threshold: u32,
    signer_count: u32,
}

impl IntentAnchorBuilder {
    pub fn new() -> Self {
        Self {
            anchor_id: None,
            plan_id: None,
            permitted_capabilities: Vec::new(),
            signer_threshold: 1,
            signer_count: 1,
        }
    }

    pub fn anchor_id(mut self, v: impl Into<String>) -> Self {
        self.anchor_id = Some(v.into());
        self
    }

    pub fn plan_id(mut self, v: impl Into<String>) -> Self {
        self.plan_id = Some(v.into());
        self
    }

    pub fn permit(mut self, cap: impl Into<String>) -> Self {
        self.permitted_capabilities.push(cap.into());
        self
    }

    pub fn permit_all<I, S>(mut self, caps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.permitted_capabilities
            .extend(caps.into_iter().map(Into::into));
        self
    }

    /// Ergonomic alias for [`Self::permit_all`] — kept as a stable surface for
    /// callers that read "permits" as a predicate verb.
    pub fn permits<I, S>(self, caps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.permit_all(caps)
    }

    pub fn signer_threshold(mut self, t: u32) -> Self {
        self.signer_threshold = t;
        self
    }

    pub fn signer_count(mut self, n: u32) -> Self {
        self.signer_count = n;
        self
    }

    pub fn build(self) -> Result<IntentAnchor, PlanContextError> {
        let anchor_id = self
            .anchor_id
            .ok_or(PlanContextError::MissingField("anchor_id"))?;
        if anchor_id.is_empty() {
            return Err(PlanContextError::EmptyField("anchor_id"));
        }
        let plan_id = self
            .plan_id
            .ok_or(PlanContextError::MissingField("plan_id"))?;
        if plan_id.is_empty() {
            return Err(PlanContextError::EmptyField("plan_id"));
        }

        if self.signer_threshold < MIN_SIGNER_THRESHOLD {
            return Err(PlanContextError::ThresholdTooLow {
                threshold: self.signer_threshold,
                min: MIN_SIGNER_THRESHOLD,
            });
        }
        if self.signer_count == 0 {
            return Err(PlanContextError::ZeroSignerCount);
        }
        if self.signer_threshold > self.signer_count {
            return Err(PlanContextError::ThresholdExceedsCount {
                threshold: self.signer_threshold,
                count: self.signer_count,
            });
        }

        let mut dedup: BTreeSet<String> = BTreeSet::new();
        for cap in self.permitted_capabilities {
            if cap.is_empty() {
                return Err(PlanContextError::EmptyCapability);
            }
            if is_wildcard_capability(&cap) {
                return Err(PlanContextError::WildcardCapability(cap));
            }
            dedup.insert(cap);
        }
        if dedup.len() > MAX_CAPABILITIES_PER_ANCHOR {
            return Err(PlanContextError::TooManyCapabilities {
                count: dedup.len(),
                max: MAX_CAPABILITIES_PER_ANCHOR,
            });
        }
        if dedup.is_empty() {
            return Err(PlanContextError::EmptyPermittedSet);
        }

        Ok(IntentAnchor {
            anchor_id,
            plan_id,
            permitted_capabilities: dedup.into_iter().collect(),
            signer_threshold: self.signer_threshold,
            signer_count: self.signer_count,
        })
    }
}

impl Default for IntentAnchorBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Reject wildcard-shaped capability IDs. Exact match on `"*"`, prefix match
/// on `"*."`, and any id containing an unescaped `*` are banned. (Rule C.1.)
fn is_wildcard_capability(cap: &str) -> bool {
    cap == "*" || cap.starts_with("*.") || cap.contains('*')
}

// ─── ScopeDimension ──────────────────────────────────────────────────────────

/// Bounded (Δv, Δh) scope delta tolerated for this plan.
///
/// The drift detector (glue #8) compares realized scope against
/// `(vertical + delta_v, horizontal + delta_h)` and emits a drift event
/// when the plan exits the envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ScopeDimension {
    pub vertical: u32,
    pub horizontal: u32,
    pub delta_v: u32,
    pub delta_h: u32,
}

impl ScopeDimension {
    pub fn new(
        vertical: u32,
        horizontal: u32,
        delta_v: u32,
        delta_h: u32,
    ) -> Result<Self, PlanContextError> {
        if delta_v > MAX_SCOPE_DELTA {
            return Err(PlanContextError::ScopeDeltaTooLarge {
                axis: "v",
                delta: delta_v,
                max: MAX_SCOPE_DELTA,
            });
        }
        if delta_h > MAX_SCOPE_DELTA {
            return Err(PlanContextError::ScopeDeltaTooLarge {
                axis: "h",
                delta: delta_h,
                max: MAX_SCOPE_DELTA,
            });
        }
        Ok(Self {
            vertical,
            horizontal,
            delta_v,
            delta_h,
        })
    }

    /// Returns the inclusive upper bounds `(v + Δv, h + Δh)` the drift
    /// detector compares against. Saturating addition (never panics).
    pub fn upper_bounds(&self) -> (u32, u32) {
        (
            self.vertical.saturating_add(self.delta_v),
            self.horizontal.saturating_add(self.delta_h),
        )
    }
}

// ─── QualityFloor ────────────────────────────────────────────────────────────

/// Monotonic quality ratchet in basis points `[0, QUALITY_FLOOR_MAX_BPS]`.
/// Ratcheting *up* is allowed; ratcheting *down* is rejected fail-closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct QualityFloor {
    pub floor_bps: u32,
}

impl QualityFloor {
    pub fn new(floor_bps: u32) -> Result<Self, PlanContextError> {
        if floor_bps > QUALITY_FLOOR_MAX_BPS {
            return Err(PlanContextError::QualityFloorOutOfRange {
                bps: floor_bps,
                max: QUALITY_FLOOR_MAX_BPS,
            });
        }
        Ok(Self { floor_bps })
    }

    /// Returns a floor ratcheted *up* to `new_floor_bps`. Rejects any attempt
    /// to lower.
    pub fn ratchet(self, new_floor_bps: u32) -> Result<Self, PlanContextError> {
        let next = Self::new(new_floor_bps)?;
        if next.floor_bps < self.floor_bps {
            return Err(PlanContextError::QualityFloorDowngrade {
                prev: self.floor_bps,
                next: next.floor_bps,
            });
        }
        Ok(next)
    }
}

// ─── PlanContext (the glue) ──────────────────────────────────────────────────

/// Fully-wired plan execution context. All fields are explicit — there is no
/// mutable global state behind this struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct PlanContext {
    pub version: u32,
    pub plan_id: String,
    pub intent_anchor: IntentAnchor,
    pub scope_dimension: ScopeDimension,
    pub quality_floor: QualityFloor,
    pub audit_mode: AuditMode,
    pub capability_ids: Vec<String>,
    pub created_at_epoch: u64,
    /// SHA-256 digest of the serialized [`urace_config::DriftGuardConfig`]
    /// observed at plan creation. Drift #D invariant: the resolver's live
    /// config digest MUST equal this value, else the plan is re-anchored.
    #[serde(default)]
    pub drift_guard_digest: Option<[u8; 32]>,
    /// SHA-256 digest of the serialized `DriftMarket` EMA snapshot observed
    /// at plan creation. Drift #D invariant: the resolver's live market
    /// digest MUST equal this value, else the plan is re-anchored.
    #[serde(default)]
    pub drift_market_digest: Option<[u8; 32]>,
}

impl PlanContext {
    /// Deterministic length-prefix canonical bytes. Two equal
    /// [`PlanContext`]s produce byte-identical output; distinct contexts
    /// differ in at least one byte.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        write_bytes(&mut out, b"urace.goals.plan_context.v1");
        out.extend_from_slice(&self.version.to_le_bytes());
        write_bytes(&mut out, self.plan_id.as_bytes());
        write_bytes(&mut out, self.intent_anchor.anchor_id.as_bytes());
        write_bytes(&mut out, self.intent_anchor.plan_id.as_bytes());
        out.extend_from_slice(
            &(self.intent_anchor.permitted_capabilities.len() as u64).to_le_bytes(),
        );
        for cap in &self.intent_anchor.permitted_capabilities {
            write_bytes(&mut out, cap.as_bytes());
        }
        out.extend_from_slice(&self.intent_anchor.signer_threshold.to_le_bytes());
        out.extend_from_slice(&self.intent_anchor.signer_count.to_le_bytes());
        out.extend_from_slice(&self.scope_dimension.vertical.to_le_bytes());
        out.extend_from_slice(&self.scope_dimension.horizontal.to_le_bytes());
        out.extend_from_slice(&self.scope_dimension.delta_v.to_le_bytes());
        out.extend_from_slice(&self.scope_dimension.delta_h.to_le_bytes());
        out.extend_from_slice(&self.quality_floor.floor_bps.to_le_bytes());
        out.push(match self.audit_mode {
            AuditMode::Standard => 0,
            AuditMode::Pessimist => 1,
            AuditMode::Adversarial => 2,
        });
        out.extend_from_slice(&(self.capability_ids.len() as u64).to_le_bytes());
        for c in &self.capability_ids {
            write_bytes(&mut out, c.as_bytes());
        }
        out.extend_from_slice(&self.created_at_epoch.to_le_bytes());
        match self.drift_guard_digest {
            Some(d) => {
                out.push(1);
                out.extend_from_slice(&d);
            }
            None => out.push(0),
        }
        match self.drift_market_digest {
            Some(d) => {
                out.push(1);
                out.extend_from_slice(&d);
            }
            None => out.push(0),
        }
        out
    }

    /// SHA-256 of [`Self::canonical_bytes`]; convenient for ledger / audit
    /// cross-reference.
    pub fn digest_hex(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.canonical_bytes());
        hex::encode(h.finalize())
    }
}

fn write_bytes(buf: &mut Vec<u8>, b: &[u8]) {
    buf.extend_from_slice(&(b.len() as u64).to_le_bytes());
    buf.extend_from_slice(b);
}

/// Builds a validated [`PlanContext`].
pub struct PlanContextBuilder {
    plan_id: Option<String>,
    intent_anchor: Option<IntentAnchor>,
    scope_dimension: Option<ScopeDimension>,
    quality_floor: Option<QualityFloor>,
    audit_mode: AuditMode,
    capability_ids: Vec<String>,
    created_at_epoch: u64,
    drift_guard_digest: Option<[u8; 32]>,
    drift_market_digest: Option<[u8; 32]>,
}

impl PlanContextBuilder {
    pub fn new() -> Self {
        Self {
            plan_id: None,
            intent_anchor: None,
            scope_dimension: None,
            quality_floor: None,
            audit_mode: AuditMode::Standard,
            capability_ids: Vec::new(),
            created_at_epoch: 0,
            drift_guard_digest: None,
            drift_market_digest: None,
        }
    }

    pub fn plan_id(mut self, v: impl Into<String>) -> Self {
        self.plan_id = Some(v.into());
        self
    }
    pub fn intent_anchor(mut self, a: IntentAnchor) -> Self {
        self.intent_anchor = Some(a);
        self
    }
    pub fn scope_dimension(mut self, s: ScopeDimension) -> Self {
        self.scope_dimension = Some(s);
        self
    }
    pub fn quality_floor(mut self, q: QualityFloor) -> Self {
        self.quality_floor = Some(q);
        self
    }
    pub fn audit_mode(mut self, m: AuditMode) -> Self {
        self.audit_mode = m;
        self
    }
    pub fn capability(mut self, c: impl Into<String>) -> Self {
        self.capability_ids.push(c.into());
        self
    }
    pub fn capabilities<I, S>(mut self, caps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.capability_ids.extend(caps.into_iter().map(Into::into));
        self
    }
    /// Snapshot the resolver's `DriftGuardConfig` digest at plan creation so
    /// bonded drift resolution can detect config drift between anchor and
    /// resolve time (Drift #D).
    pub fn drift_guard_digest(mut self, d: [u8; 32]) -> Self {
        self.drift_guard_digest = Some(d);
        self
    }

    /// Snapshot the `DriftMarket` EMA digest at plan creation (Drift #D).
    pub fn drift_market_digest(mut self, d: [u8; 32]) -> Self {
        self.drift_market_digest = Some(d);
        self
    }

    pub fn created_at_epoch(mut self, e: u64) -> Self {
        self.created_at_epoch = e;
        self
    }

    pub fn build(self) -> Result<PlanContext, PlanContextError> {
        let plan_id = self
            .plan_id
            .ok_or(PlanContextError::MissingField("plan_id"))?;
        if plan_id.is_empty() {
            return Err(PlanContextError::EmptyField("plan_id"));
        }
        let intent_anchor = self
            .intent_anchor
            .ok_or(PlanContextError::MissingField("intent_anchor"))?;
        if intent_anchor.plan_id != plan_id {
            return Err(PlanContextError::AnchorPlanIdMismatch {
                expected: plan_id,
                actual: intent_anchor.plan_id,
            });
        }
        let scope_dimension = self
            .scope_dimension
            .ok_or(PlanContextError::MissingField("scope_dimension"))?;
        let quality_floor = self
            .quality_floor
            .ok_or(PlanContextError::MissingField("quality_floor"))?;

        let mut dedup: BTreeSet<String> = BTreeSet::new();
        for cap in self.capability_ids {
            if cap.is_empty() {
                return Err(PlanContextError::EmptyCapability);
            }
            if !intent_anchor.permitted_capabilities.contains(&cap) {
                return Err(PlanContextError::CapabilityNotPermitted(cap));
            }
            dedup.insert(cap);
        }
        if dedup.is_empty() {
            return Err(PlanContextError::EmptyCapabilityIds);
        }
        if dedup.len() > intent_anchor.permitted_capabilities.len() {
            return Err(PlanContextError::TooManyCapabilities {
                count: dedup.len(),
                max: intent_anchor.permitted_capabilities.len(),
            });
        }

        Ok(PlanContext {
            version: PLAN_CONTEXT_VERSION,
            plan_id,
            intent_anchor,
            scope_dimension,
            quality_floor,
            audit_mode: self.audit_mode,
            capability_ids: dedup.into_iter().collect(),
            created_at_epoch: self.created_at_epoch,
            drift_guard_digest: self.drift_guard_digest,
            drift_market_digest: self.drift_market_digest,
        })
    }
}

impl Default for PlanContextBuilder {
    fn default() -> Self {
        Self::new()
    }
}

// ─── Error ───────────────────────────────────────────────────────────────────

/// Errors surfaced during plan-context construction.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlanContextError {
    #[error("missing required field: {0}")]
    MissingField(&'static str),
    #[error("empty required field: {0}")]
    EmptyField(&'static str),
    #[error("signer threshold {threshold} below minimum {min}")]
    ThresholdTooLow { threshold: u32, min: u32 },
    #[error("signer count must be > 0")]
    ZeroSignerCount,
    #[error("signer threshold {threshold} exceeds signer count {count}")]
    ThresholdExceedsCount { threshold: u32, count: u32 },
    #[error("capability id empty")]
    EmptyCapability,
    #[error("wildcard capability id not allowed: {0}")]
    WildcardCapability(String),
    #[error("too many capabilities: {count} > max {max}")]
    TooManyCapabilities { count: usize, max: usize },
    #[error("permitted capability set is empty")]
    EmptyPermittedSet,
    #[error("capability_ids is empty — plan must declare at least one")]
    EmptyCapabilityIds,
    #[error("capability {0} not in anchor permitted set")]
    CapabilityNotPermitted(String),
    #[error("scope delta on axis {axis} is {delta}, max {max}")]
    ScopeDeltaTooLarge {
        axis: &'static str,
        delta: u32,
        max: u32,
    },
    #[error("quality floor {bps} bps exceeds max {max} bps")]
    QualityFloorOutOfRange { bps: u32, max: u32 },
    #[error("quality floor downgrade rejected (prev {prev} > next {next})")]
    QualityFloorDowngrade { prev: u32, next: u32 },
    #[error("anchor plan_id mismatch: context {expected}, anchor {actual}")]
    AnchorPlanIdMismatch { expected: String, actual: String },
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(plan_id: &str) -> IntentAnchor {
        IntentAnchorBuilder::new()
            .anchor_id("anc-1")
            .plan_id(plan_id)
            .permit_all(["cap.read", "cap.write", "cap.mint"])
            .signer_threshold(2)
            .signer_count(3)
            .build()
            .unwrap()
    }

    fn ctx() -> PlanContext {
        PlanContextBuilder::new()
            .plan_id("plan-x")
            .intent_anchor(anchor("plan-x"))
            .scope_dimension(ScopeDimension::new(1, 2, 3, 4).unwrap())
            .quality_floor(QualityFloor::new(5_000).unwrap())
            .audit_mode(AuditMode::Pessimist)
            .capability("cap.read")
            .capability("cap.mint")
            .created_at_epoch(100)
            .build()
            .unwrap()
    }

    #[test]
    fn valid_construction_roundtrip() {
        let c = ctx();
        assert_eq!(c.plan_id, "plan-x");
        assert_eq!(c.capability_ids, vec!["cap.mint", "cap.read"]); // sorted
        assert_eq!(c.audit_mode, AuditMode::Pessimist);
        assert_eq!(c.quality_floor.floor_bps, 5_000);
    }

    #[test]
    fn anchor_plan_id_mismatch_rejected() {
        let err = PlanContextBuilder::new()
            .plan_id("plan-x")
            .intent_anchor(anchor("plan-OTHER"))
            .scope_dimension(ScopeDimension::new(0, 0, 0, 0).unwrap())
            .quality_floor(QualityFloor::new(0).unwrap())
            .capability("cap.read")
            .build()
            .unwrap_err();
        assert!(matches!(err, PlanContextError::AnchorPlanIdMismatch { .. }));
    }

    #[test]
    fn capability_outside_anchor_rejected() {
        let err = PlanContextBuilder::new()
            .plan_id("p")
            .intent_anchor(anchor("p"))
            .scope_dimension(ScopeDimension::new(0, 0, 0, 0).unwrap())
            .quality_floor(QualityFloor::new(0).unwrap())
            .capability("cap.unknown")
            .build()
            .unwrap_err();
        assert_eq!(
            err,
            PlanContextError::CapabilityNotPermitted("cap.unknown".into())
        );
    }

    #[test]
    fn empty_capability_ids_rejected() {
        let err = PlanContextBuilder::new()
            .plan_id("p")
            .intent_anchor(anchor("p"))
            .scope_dimension(ScopeDimension::new(0, 0, 0, 0).unwrap())
            .quality_floor(QualityFloor::new(0).unwrap())
            .build()
            .unwrap_err();
        assert_eq!(err, PlanContextError::EmptyCapabilityIds);
    }

    #[test]
    fn anchor_wildcard_capability_rejected() {
        let err = IntentAnchorBuilder::new()
            .anchor_id("a")
            .plan_id("p")
            .permit("*")
            .build()
            .unwrap_err();
        assert_eq!(err, PlanContextError::WildcardCapability("*".into()));
    }

    #[test]
    fn anchor_prefix_wildcard_rejected() {
        let err = IntentAnchorBuilder::new()
            .anchor_id("a")
            .plan_id("p")
            .permit("*.read")
            .build()
            .unwrap_err();
        assert!(matches!(err, PlanContextError::WildcardCapability(_)));
    }

    #[test]
    fn anchor_too_many_capabilities_rejected() {
        let caps: Vec<String> = (0..=MAX_CAPABILITIES_PER_ANCHOR)
            .map(|i| format!("cap.{i}"))
            .collect();
        let err = IntentAnchorBuilder::new()
            .anchor_id("a")
            .plan_id("p")
            .permit_all(caps)
            .build()
            .unwrap_err();
        assert!(matches!(err, PlanContextError::TooManyCapabilities { .. }));
    }

    #[test]
    fn anchor_threshold_exceeds_count_rejected() {
        let err = IntentAnchorBuilder::new()
            .anchor_id("a")
            .plan_id("p")
            .permit("cap.a")
            .signer_threshold(5)
            .signer_count(3)
            .build()
            .unwrap_err();
        assert_eq!(
            err,
            PlanContextError::ThresholdExceedsCount {
                threshold: 5,
                count: 3,
            }
        );
    }

    #[test]
    fn anchor_zero_threshold_rejected() {
        let err = IntentAnchorBuilder::new()
            .anchor_id("a")
            .plan_id("p")
            .permit("cap.a")
            .signer_threshold(0)
            .signer_count(1)
            .build()
            .unwrap_err();
        assert!(matches!(err, PlanContextError::ThresholdTooLow { .. }));
    }

    #[test]
    fn scope_delta_over_cap_rejected() {
        let err = ScopeDimension::new(0, 0, MAX_SCOPE_DELTA + 1, 0).unwrap_err();
        assert!(matches!(err, PlanContextError::ScopeDeltaTooLarge { .. }));
    }

    #[test]
    fn scope_upper_bounds_saturates() {
        let s = ScopeDimension::new(u32::MAX, u32::MAX, 4, 4).unwrap();
        assert_eq!(s.upper_bounds(), (u32::MAX, u32::MAX));
    }

    #[test]
    fn quality_floor_out_of_range_rejected() {
        let err = QualityFloor::new(QUALITY_FLOOR_MAX_BPS + 1).unwrap_err();
        assert!(matches!(
            err,
            PlanContextError::QualityFloorOutOfRange { .. }
        ));
    }

    #[test]
    fn quality_floor_ratchet_up_ok() {
        let q = QualityFloor::new(1_000).unwrap();
        let next = q.ratchet(2_000).unwrap();
        assert_eq!(next.floor_bps, 2_000);
        let same = q.ratchet(1_000).unwrap();
        assert_eq!(same.floor_bps, 1_000);
    }

    #[test]
    fn quality_floor_ratchet_down_rejected() {
        let q = QualityFloor::new(5_000).unwrap();
        let err = q.ratchet(4_999).unwrap_err();
        assert!(matches!(
            err,
            PlanContextError::QualityFloorDowngrade { .. }
        ));
    }

    #[test]
    fn canonical_bytes_deterministic() {
        let a = ctx();
        let b = ctx();
        assert_eq!(a.canonical_bytes(), b.canonical_bytes());
        assert_eq!(a.digest_hex(), b.digest_hex());
    }

    #[test]
    fn canonical_bytes_differ_across_contexts() {
        let a = ctx();
        let b = PlanContextBuilder::new()
            .plan_id("plan-x")
            .intent_anchor(anchor("plan-x"))
            .scope_dimension(ScopeDimension::new(1, 2, 3, 4).unwrap())
            .quality_floor(QualityFloor::new(5_000).unwrap())
            .audit_mode(AuditMode::Adversarial)
            .capability("cap.read")
            .capability("cap.mint")
            .created_at_epoch(100)
            .build()
            .unwrap();
        assert_ne!(a.canonical_bytes(), b.canonical_bytes());
    }

    #[test]
    fn unknown_field_rejected_by_serde() {
        let ok_json = serde_json::to_string(&ctx()).unwrap();
        let bad_json = ok_json.replace("\"audit_mode\":", "\"evil_field\":1,\"audit_mode\":");
        let r: Result<PlanContext, _> = serde_json::from_str(&bad_json);
        assert!(r.is_err());
    }

    #[test]
    fn roundtrip_through_serde_preserves_bytes() {
        let c = ctx();
        let j = serde_json::to_string(&c).unwrap();
        let back: PlanContext = serde_json::from_str(&j).unwrap();
        assert_eq!(c, back);
        assert_eq!(c.canonical_bytes(), back.canonical_bytes());
    }

    #[test]
    fn capability_ids_deduped_and_sorted() {
        let c = PlanContextBuilder::new()
            .plan_id("p")
            .intent_anchor(anchor("p"))
            .scope_dimension(ScopeDimension::new(0, 0, 0, 0).unwrap())
            .quality_floor(QualityFloor::new(0).unwrap())
            .capability("cap.write")
            .capability("cap.read")
            .capability("cap.read")
            .build()
            .unwrap();
        assert_eq!(c.capability_ids, vec!["cap.read", "cap.write"]);
    }

    #[test]
    fn audit_mode_serde_roundtrip() {
        for m in [
            AuditMode::Standard,
            AuditMode::Pessimist,
            AuditMode::Adversarial,
        ] {
            let j = serde_json::to_string(&m).unwrap();
            let back: AuditMode = serde_json::from_str(&j).unwrap();
            assert_eq!(m, back);
        }
    }
}
