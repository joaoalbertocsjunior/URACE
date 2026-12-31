//! `evidence_grader` — Glue #7. Grades claims E0..E5 and enforces the
//! **Evidence-grade invariant**:
//!
//! > No E0 claim satisfies E3+ acceptance. Evidence grade is part of
//! > `QualityScorer` input; unverified (E0) claims score 0.0 after discount.
//!
//! # Grade ladder (strict total order, higher = stronger)
//!
//! * `E0` — Unverified / self-attested only. Discount 100% (score → 0.0).
//! * `E1` — Automated syntactic check (lint, compile, fmt). Discount 75%.
//! * `E2` — Automated semantic check (unit tests pass). Discount 50%.
//! * `E3` — Cross-verified (independent reviewer OR property/mutation test). Discount 25%.
//! * `E4` — Reproduced on a second peer with signed audit. Discount 10%.
//! * `E5` — Governance-ratified / cryptographically proven (zk, formal). Discount 0%.
//!
//! The discount table is immutable and ownership of its values is centralized
//! here; any crate consuming an `EvidenceGrade` imports — never duplicates — the
//! numbers. Discounts are expressed in basis points (bps) to preserve the
//! `no floats on canonical paths` determinism invariant.
//!
//! # Fail-closed defaults
//!
//! * Missing / unknown grade → treated as `E0`.
//! * Acceptance check with required floor `>= E3` and claim at `E0` returns
//!   [`EvidenceError::BelowAcceptanceFloor`]; never silently upgraded.
//! * Serde: `#[serde(deny_unknown_fields)]` on every public struct.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Discount floor expressed in bps. Owned here; do not duplicate.
pub const BPS_DENOMINATOR: u16 = 10_000;

/// Grade ladder. `Ord` is the canonical strict-weak order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum EvidenceGrade {
    /// Self-attested, unverified.
    E0,
    /// Syntactic automation (compile / lint / fmt).
    E1,
    /// Semantic automation (unit tests pass).
    E2,
    /// Cross-verified (independent reviewer OR property/mutation test).
    E3,
    /// Reproduced on a second peer with signed audit.
    E4,
    /// Governance-ratified / cryptographically proven.
    E5,
}

impl EvidenceGrade {
    /// Stable numeric rank. `u8` for canonical-byte determinism.
    pub const fn rank(self) -> u8 {
        match self {
            EvidenceGrade::E0 => 0,
            EvidenceGrade::E1 => 1,
            EvidenceGrade::E2 => 2,
            EvidenceGrade::E3 => 3,
            EvidenceGrade::E4 => 4,
            EvidenceGrade::E5 => 5,
        }
    }

    /// Reverse of `rank`; returns `None` for out-of-range input (fail-closed).
    pub const fn from_rank(rank: u8) -> Option<Self> {
        match rank {
            0 => Some(EvidenceGrade::E0),
            1 => Some(EvidenceGrade::E1),
            2 => Some(EvidenceGrade::E2),
            3 => Some(EvidenceGrade::E3),
            4 => Some(EvidenceGrade::E4),
            5 => Some(EvidenceGrade::E5),
            _ => None,
        }
    }

    /// Discount in bps applied to the raw quality score.
    /// `score_after = score_before * (BPS_DENOMINATOR - discount_bps) / BPS_DENOMINATOR`
    pub const fn discount_bps(self) -> u16 {
        match self {
            EvidenceGrade::E0 => 10_000, // 100% — score goes to zero
            EvidenceGrade::E1 => 7_500,
            EvidenceGrade::E2 => 5_000,
            EvidenceGrade::E3 => 2_500,
            EvidenceGrade::E4 => 1_000,
            EvidenceGrade::E5 => 0,
        }
    }

    /// Applies the grade discount to a raw score expressed in bps.
    /// Uses integer math exclusively — no floats on canonical paths.
    pub const fn apply_discount_bps(self, raw_score_bps: u32) -> u32 {
        let remainder = (BPS_DENOMINATOR as u32).saturating_sub(self.discount_bps() as u32);
        raw_score_bps
            .saturating_mul(remainder)
            .saturating_div(BPS_DENOMINATOR as u32)
    }

    /// Enforces the invariant: `grade >= required` or deny.
    pub fn check_acceptance(self, required: EvidenceGrade) -> Result<(), EvidenceError> {
        if self.rank() < required.rank() {
            return Err(EvidenceError::BelowAcceptanceFloor {
                claim_grade: self,
                required,
            });
        }
        Ok(())
    }

    /// Returns the next-higher grade, or `None` at `E5` (top of ladder).
    pub const fn promoted(self) -> Option<Self> {
        Self::from_rank(self.rank() + 1)
    }

    /// Returns the next-lower grade, or `None` at `E0` (bottom).
    pub const fn demoted(self) -> Option<Self> {
        match self.rank() {
            0 => None,
            r => Self::from_rank(r - 1),
        }
    }

    /// All variants in strict-ascending order. Stable; audit-safe to iterate.
    pub const fn all() -> &'static [EvidenceGrade] {
        &[
            EvidenceGrade::E0,
            EvidenceGrade::E1,
            EvidenceGrade::E2,
            EvidenceGrade::E3,
            EvidenceGrade::E4,
            EvidenceGrade::E5,
        ]
    }
}

impl Default for EvidenceGrade {
    /// Fail-closed default: an unknown source yields `E0`.
    fn default() -> Self {
        EvidenceGrade::E0
    }
}

impl Ord for EvidenceGrade {
    fn cmp(&self, other: &Self) -> Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl PartialOrd for EvidenceGrade {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for EvidenceGrade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "E{}", self.rank())
    }
}

// ── Claim + artifact types ───────────────────────────────────────────────────

/// Pointer to an artifact that backs a claim. Opaque to this crate; the
/// surrounding crate maps it to a storage slot (DSSE envelope, log hash,
/// repro-ticket id, etc.). Content-addressed by `blake3`/`sha256` hex digest
/// at the caller; length-bound to 128 chars.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    /// Hex digest (lowercase) of the artifact. Length 1..=128.
    pub digest_hex: String,
    /// Short tag describing the artifact kind (e.g. `"dsse"`, `"testlog"`,
    /// `"repro-ticket"`). Length 1..=32 ASCII.
    pub kind: String,
}

impl ArtifactRef {
    /// Max digest string length (hex of 512-bit hash = 128 chars).
    pub const MAX_DIGEST_LEN: usize = 128;
    /// Max kind tag length.
    pub const MAX_KIND_LEN: usize = 32;

    pub fn new<D: Into<String>, K: Into<String>>(
        digest_hex: D,
        kind: K,
    ) -> Result<Self, EvidenceError> {
        let digest_hex = digest_hex.into();
        let kind = kind.into();
        if digest_hex.is_empty() || digest_hex.len() > Self::MAX_DIGEST_LEN {
            return Err(EvidenceError::BadArtifactDigest);
        }
        if !digest_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(EvidenceError::BadArtifactDigest);
        }
        if digest_hex.bytes().any(|b| b.is_ascii_uppercase()) {
            return Err(EvidenceError::BadArtifactDigest);
        }
        if kind.is_empty() || kind.len() > Self::MAX_KIND_LEN {
            return Err(EvidenceError::BadArtifactKind);
        }
        if !kind
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(EvidenceError::BadArtifactKind);
        }
        Ok(Self { digest_hex, kind })
    }
}

/// A graded claim: the grade decision plus the artifacts that justify it.
/// `#[non_exhaustive]` so future fields (e.g. `validity_window`) are additive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct GradedClaim {
    /// Opaque claim identifier. ASCII, 1..=64 chars.
    pub claim_id: String,
    /// Grade assigned by the grader at construction time.
    pub grade: EvidenceGrade,
    /// Backing artifacts (deduplicated, sorted by digest_hex for determinism).
    pub artifacts: Vec<ArtifactRef>,
}

impl GradedClaim {
    /// Max claim-id length.
    pub const MAX_CLAIM_ID_LEN: usize = 64;
    /// Max artifact count.
    pub const MAX_ARTIFACTS: usize = 64;

    /// Minimum artifacts required per grade (invariant: stronger grade needs
    /// at least as many artifacts as weaker ones, strictly more at `E3+`).
    pub const fn min_artifacts_for(grade: EvidenceGrade) -> usize {
        match grade {
            EvidenceGrade::E0 => 0,
            EvidenceGrade::E1 => 1,
            EvidenceGrade::E2 => 1,
            EvidenceGrade::E3 => 2,
            EvidenceGrade::E4 => 3,
            EvidenceGrade::E5 => 3,
        }
    }

    pub fn new<S: Into<String>>(
        claim_id: S,
        grade: EvidenceGrade,
        mut artifacts: Vec<ArtifactRef>,
    ) -> Result<Self, EvidenceError> {
        let claim_id = claim_id.into();
        if claim_id.is_empty() || claim_id.len() > Self::MAX_CLAIM_ID_LEN {
            return Err(EvidenceError::BadClaimId);
        }
        if !claim_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        {
            return Err(EvidenceError::BadClaimId);
        }
        if artifacts.len() > Self::MAX_ARTIFACTS {
            return Err(EvidenceError::TooManyArtifacts);
        }
        // Dedup + canonical sort for deterministic canonical bytes.
        artifacts.sort_by(|a, b| a.digest_hex.cmp(&b.digest_hex));
        artifacts.dedup_by(|a, b| a.digest_hex == b.digest_hex);
        let required = Self::min_artifacts_for(grade);
        if artifacts.len() < required {
            return Err(EvidenceError::InsufficientArtifacts {
                grade,
                have: artifacts.len(),
                need: required,
            });
        }
        Ok(Self {
            claim_id,
            grade,
            artifacts,
        })
    }

    /// Enforces the invariant in a single call site.
    pub fn check_acceptance(&self, required: EvidenceGrade) -> Result<(), EvidenceError> {
        self.grade.check_acceptance(required)
    }

    /// Canonical bytes: length-prefix fields for deterministic hashing / audit.
    /// Format: `len(claim_id) ++ claim_id ++ rank ++ len(artifacts) ++
    ///          { len(kind) ++ kind ++ len(digest) ++ digest }*`
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.artifacts.len() * 96);
        out.extend_from_slice(&(self.claim_id.len() as u32).to_be_bytes());
        out.extend_from_slice(self.claim_id.as_bytes());
        out.push(self.grade.rank());
        out.extend_from_slice(&(self.artifacts.len() as u32).to_be_bytes());
        for a in &self.artifacts {
            out.extend_from_slice(&(a.kind.len() as u32).to_be_bytes());
            out.extend_from_slice(a.kind.as_bytes());
            out.extend_from_slice(&(a.digest_hex.len() as u32).to_be_bytes());
            out.extend_from_slice(a.digest_hex.as_bytes());
        }
        out
    }
}

// ── Grader trait + default grader ────────────────────────────────────────────

/// Pluggable grader. Implementors map a source-specific context to a grade.
/// Implementations MUST be deterministic and side-effect-free.
pub trait EvidenceGrader: Send + Sync {
    /// Grade the supplied source. Returning `Err` fails-closed to `E0`
    /// at the call site via [`grade_or_e0`].
    fn grade(&self, source: &EvidenceSource<'_>) -> Result<EvidenceGrade, EvidenceError>;
}

/// Caller-provided context describing *what kind of evidence* is on the table.
/// This is a view, not owned data; fail-closed when any field is missing.
#[derive(Debug, Clone)]
pub struct EvidenceSource<'a> {
    /// `true` if syntactic automation (compile / lint) passed.
    pub syntactic_pass: bool,
    /// `true` if semantic automation (unit tests) passed.
    pub semantic_pass: bool,
    /// Count of independent reviewers whose signatures are present.
    pub independent_reviewers: u8,
    /// `true` if property / mutation / fuzz coverage is attested.
    pub property_or_mutation: bool,
    /// Count of distinct peers that reproduced the claim with a signed audit.
    pub reproduced_on_peers: u8,
    /// `true` if a governance ratification exists for the claim.
    pub governance_ratified: bool,
    /// `true` if a zero-knowledge / formal proof is attached.
    pub cryptographic_proof: bool,
    /// Verifier identity for audit — opaque bytes, not interpreted.
    pub verifier_hint: &'a [u8],
}

impl<'a> EvidenceSource<'a> {
    pub fn empty() -> Self {
        Self {
            syntactic_pass: false,
            semantic_pass: false,
            independent_reviewers: 0,
            property_or_mutation: false,
            reproduced_on_peers: 0,
            governance_ratified: false,
            cryptographic_proof: false,
            verifier_hint: &[],
        }
    }
}

/// Reference grader. Table-driven, fail-closed, deterministic.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultEvidenceGrader;

impl EvidenceGrader for DefaultEvidenceGrader {
    fn grade(&self, s: &EvidenceSource<'_>) -> Result<EvidenceGrade, EvidenceError> {
        // Climb the ladder; each tier requires all weaker tiers AND its own gate.
        let mut grade = EvidenceGrade::E0;
        if s.syntactic_pass {
            grade = EvidenceGrade::E1;
        }
        if grade >= EvidenceGrade::E1 && s.semantic_pass {
            grade = EvidenceGrade::E2;
        }
        if grade >= EvidenceGrade::E2 && (s.independent_reviewers >= 1 || s.property_or_mutation) {
            grade = EvidenceGrade::E3;
        }
        if grade >= EvidenceGrade::E3 && s.reproduced_on_peers >= 1 {
            grade = EvidenceGrade::E4;
        }
        if grade >= EvidenceGrade::E4 && (s.governance_ratified || s.cryptographic_proof) {
            grade = EvidenceGrade::E5;
        }
        Ok(grade)
    }
}

/// Convenience wrapper: calls grader; any `Err` fails closed to `E0`.
pub fn grade_or_e0<G: EvidenceGrader>(g: &G, s: &EvidenceSource<'_>) -> EvidenceGrade {
    g.grade(s).unwrap_or(EvidenceGrade::E0)
}

// ── Errors ───────────────────────────────────────────────────────────────────

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EvidenceError {
    #[error("claim grade {claim_grade} is below acceptance floor {required}")]
    BelowAcceptanceFloor {
        claim_grade: EvidenceGrade,
        required: EvidenceGrade,
    },
    #[error("insufficient artifacts for grade {grade}: have {have}, need {need}")]
    InsufficientArtifacts {
        grade: EvidenceGrade,
        have: usize,
        need: usize,
    },
    #[error("too many artifacts (> {})", GradedClaim::MAX_ARTIFACTS)]
    TooManyArtifacts,
    #[error("bad claim id (empty, too long, or non-ASCII)")]
    BadClaimId,
    #[error("bad artifact digest (empty, too long, non-lowercase-hex)")]
    BadArtifactDigest,
    #[error("bad artifact kind (empty, too long, non-alphanumeric)")]
    BadArtifactKind,
    #[error("grader internal error: {0}")]
    GraderInternal(&'static str),
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn a(dig: &str, kind: &str) -> ArtifactRef {
        ArtifactRef::new(dig, kind).expect("artifact")
    }

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    #[test]
    fn rank_roundtrip_covers_all_variants() {
        for g in EvidenceGrade::all() {
            assert_eq!(EvidenceGrade::from_rank(g.rank()), Some(*g));
        }
        assert_eq!(EvidenceGrade::from_rank(6), None);
        assert_eq!(EvidenceGrade::from_rank(255), None);
    }

    #[test]
    fn rank_is_strict_total_order() {
        let mut prev = EvidenceGrade::E0.rank();
        for g in &EvidenceGrade::all()[1..] {
            assert!(g.rank() > prev, "rank must be strictly increasing");
            prev = g.rank();
        }
    }

    #[test]
    fn ord_respects_rank() {
        assert!(EvidenceGrade::E0 < EvidenceGrade::E1);
        assert!(EvidenceGrade::E1 < EvidenceGrade::E3);
        assert!(EvidenceGrade::E5 > EvidenceGrade::E4);
        assert_eq!(EvidenceGrade::E2.cmp(&EvidenceGrade::E2), Ordering::Equal);
    }

    #[test]
    fn discount_table_monotonic_nonincreasing() {
        let mut prev = EvidenceGrade::E0.discount_bps();
        for g in &EvidenceGrade::all()[1..] {
            assert!(
                g.discount_bps() <= prev,
                "discount must be non-increasing with grade"
            );
            prev = g.discount_bps();
        }
    }

    #[test]
    fn e0_discount_sends_score_to_zero() {
        assert_eq!(EvidenceGrade::E0.apply_discount_bps(10_000), 0);
        assert_eq!(EvidenceGrade::E0.apply_discount_bps(1), 0);
        assert_eq!(EvidenceGrade::E0.apply_discount_bps(u32::MAX), 0);
    }

    #[test]
    fn e5_discount_is_zero() {
        assert_eq!(EvidenceGrade::E5.apply_discount_bps(5_000), 5_000);
        assert_eq!(EvidenceGrade::E5.apply_discount_bps(10_000), 10_000);
    }

    #[test]
    fn apply_discount_integer_math_no_overflow() {
        // Confirm saturating math on edge values.
        let _ = EvidenceGrade::E3.apply_discount_bps(u32::MAX);
    }

    #[test]
    fn check_acceptance_denies_below_floor() {
        assert!(matches!(
            EvidenceGrade::E0.check_acceptance(EvidenceGrade::E3),
            Err(EvidenceError::BelowAcceptanceFloor {
                claim_grade: EvidenceGrade::E0,
                required: EvidenceGrade::E3,
            })
        ));
    }

    #[test]
    fn check_acceptance_allows_equal_and_above() {
        assert!(EvidenceGrade::E3
            .check_acceptance(EvidenceGrade::E3)
            .is_ok());
        assert!(EvidenceGrade::E5
            .check_acceptance(EvidenceGrade::E3)
            .is_ok());
    }

    #[test]
    fn invariant_no_e0_satisfies_e3plus_floors() {
        // The headline invariant, asserted on every ≥ E3 floor.
        for required in [EvidenceGrade::E3, EvidenceGrade::E4, EvidenceGrade::E5] {
            let r = EvidenceGrade::E0.check_acceptance(required);
            assert!(
                matches!(r, Err(EvidenceError::BelowAcceptanceFloor { .. })),
                "E0 must never satisfy {required}+"
            );
        }
    }

    #[test]
    fn default_grader_climbs_ladder_correctly() {
        let g = DefaultEvidenceGrader;
        let mut s = EvidenceSource::empty();
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E0);
        s.syntactic_pass = true;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E1);
        s.semantic_pass = true;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E2);
        s.independent_reviewers = 1;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E3);
        s.reproduced_on_peers = 1;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E4);
        s.cryptographic_proof = true;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E5);
    }

    #[test]
    fn default_grader_requires_all_lower_tiers() {
        // Skipping a lower tier must NOT jump a higher tier.
        let g = DefaultEvidenceGrader;
        let mut s = EvidenceSource::empty();
        s.independent_reviewers = 10;
        s.reproduced_on_peers = 10;
        s.cryptographic_proof = true;
        // Without syntactic + semantic pass, cannot climb past E0.
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E0);
    }

    #[test]
    fn default_grader_property_or_reviewer_both_valid_e3_gates() {
        let g = DefaultEvidenceGrader;
        let mut s = EvidenceSource::empty();
        s.syntactic_pass = true;
        s.semantic_pass = true;
        s.property_or_mutation = true;
        assert_eq!(g.grade(&s).unwrap(), EvidenceGrade::E3);
    }

    #[test]
    fn grade_or_e0_fails_closed() {
        struct Buggy;
        impl EvidenceGrader for Buggy {
            fn grade(&self, _: &EvidenceSource<'_>) -> Result<EvidenceGrade, EvidenceError> {
                Err(EvidenceError::GraderInternal("boom"))
            }
        }
        let b = Buggy;
        let s = EvidenceSource::empty();
        assert_eq!(grade_or_e0(&b, &s), EvidenceGrade::E0);
    }

    #[test]
    fn artifact_ref_accepts_valid() {
        let a = ArtifactRef::new(h('a'), "dsse").unwrap();
        assert_eq!(a.kind, "dsse");
    }

    #[test]
    fn artifact_ref_rejects_empty_digest() {
        assert_eq!(
            ArtifactRef::new("", "dsse").unwrap_err(),
            EvidenceError::BadArtifactDigest
        );
    }

    #[test]
    fn artifact_ref_rejects_uppercase_hex() {
        assert_eq!(
            ArtifactRef::new("ABCDEF", "dsse").unwrap_err(),
            EvidenceError::BadArtifactDigest
        );
    }

    #[test]
    fn artifact_ref_rejects_non_hex() {
        assert_eq!(
            ArtifactRef::new("zzzzzz", "dsse").unwrap_err(),
            EvidenceError::BadArtifactDigest
        );
    }

    #[test]
    fn artifact_ref_rejects_bad_kind() {
        assert_eq!(
            ArtifactRef::new(h('a'), "bad kind!").unwrap_err(),
            EvidenceError::BadArtifactKind
        );
        assert_eq!(
            ArtifactRef::new(h('a'), "").unwrap_err(),
            EvidenceError::BadArtifactKind
        );
    }

    #[test]
    fn artifact_ref_rejects_oversize_digest() {
        let too_long = "a".repeat(ArtifactRef::MAX_DIGEST_LEN + 1);
        assert_eq!(
            ArtifactRef::new(too_long, "dsse").unwrap_err(),
            EvidenceError::BadArtifactDigest
        );
    }

    #[test]
    fn graded_claim_dedups_and_sorts_artifacts() {
        let arts = vec![
            a(&h('c'), "dsse"),
            a(&h('a'), "testlog"),
            a(&h('b'), "repro-ticket"),
            a(&h('a'), "testlog"), // dup
        ];
        let c = GradedClaim::new("claim.one", EvidenceGrade::E4, arts).unwrap();
        assert_eq!(c.artifacts.len(), 3);
        // Sorted by digest_hex ascending: 'a','b','c'.
        assert!(c.artifacts[0].digest_hex.starts_with('a'));
        assert!(c.artifacts[1].digest_hex.starts_with('b'));
        assert!(c.artifacts[2].digest_hex.starts_with('c'));
    }

    #[test]
    fn graded_claim_enforces_min_artifacts_per_grade() {
        // E3 requires 2 artifacts; 1 is not enough.
        let r = GradedClaim::new("c1", EvidenceGrade::E3, vec![a(&h('a'), "dsse")]);
        assert!(matches!(
            r.unwrap_err(),
            EvidenceError::InsufficientArtifacts {
                grade: EvidenceGrade::E3,
                have: 1,
                need: 2,
            }
        ));
    }

    #[test]
    fn graded_claim_e0_allows_zero_artifacts() {
        let c = GradedClaim::new("c1", EvidenceGrade::E0, vec![]).unwrap();
        assert!(c.artifacts.is_empty());
    }

    #[test]
    fn graded_claim_rejects_too_many_artifacts() {
        let arts: Vec<_> = (0..GradedClaim::MAX_ARTIFACTS + 1)
            .map(|i| a(&format!("{i:0>64x}"), "dsse"))
            .collect();
        let r = GradedClaim::new("c1", EvidenceGrade::E0, arts);
        assert_eq!(r.unwrap_err(), EvidenceError::TooManyArtifacts);
    }

    #[test]
    fn graded_claim_rejects_bad_claim_id() {
        assert_eq!(
            GradedClaim::new("", EvidenceGrade::E0, vec![]).unwrap_err(),
            EvidenceError::BadClaimId
        );
        assert_eq!(
            GradedClaim::new("has space", EvidenceGrade::E0, vec![]).unwrap_err(),
            EvidenceError::BadClaimId
        );
        let too_long = "a".repeat(GradedClaim::MAX_CLAIM_ID_LEN + 1);
        assert_eq!(
            GradedClaim::new(too_long, EvidenceGrade::E0, vec![]).unwrap_err(),
            EvidenceError::BadClaimId
        );
    }

    #[test]
    fn canonical_bytes_deterministic_and_grade_sensitive() {
        let arts = vec![a(&h('a'), "dsse"), a(&h('b'), "testlog")];
        let c1 = GradedClaim::new("c.id", EvidenceGrade::E2, arts.clone()).unwrap();
        let c2 = GradedClaim::new("c.id", EvidenceGrade::E2, arts.clone()).unwrap();
        assert_eq!(c1.canonical_bytes(), c2.canonical_bytes());
        let arts3 = vec![
            a(&h('a'), "dsse"),
            a(&h('b'), "testlog"),
            a(&h('c'), "repro"),
        ];
        let c3 = GradedClaim::new("c.id", EvidenceGrade::E3, arts3).unwrap();
        assert_ne!(c1.canonical_bytes(), c3.canonical_bytes());
    }

    #[test]
    fn graded_claim_check_acceptance_uses_invariant() {
        let c = GradedClaim::new("c.id", EvidenceGrade::E0, vec![]).unwrap();
        assert!(c.check_acceptance(EvidenceGrade::E3).is_err());
        let arts = vec![a(&h('a'), "dsse"), a(&h('b'), "testlog")];
        let c3 = GradedClaim::new("c.id", EvidenceGrade::E3, arts).unwrap();
        assert!(c3.check_acceptance(EvidenceGrade::E3).is_ok());
    }

    #[test]
    fn display_is_stable() {
        assert_eq!(format!("{}", EvidenceGrade::E3), "E3");
        assert_eq!(format!("{}", EvidenceGrade::E0), "E0");
    }

    #[test]
    fn default_is_fail_closed_e0() {
        let g: EvidenceGrade = Default::default();
        assert_eq!(g, EvidenceGrade::E0);
    }

    #[test]
    fn promote_and_demote_are_total() {
        assert_eq!(EvidenceGrade::E0.promoted(), Some(EvidenceGrade::E1));
        assert_eq!(EvidenceGrade::E5.promoted(), None);
        assert_eq!(EvidenceGrade::E5.demoted(), Some(EvidenceGrade::E4));
        assert_eq!(EvidenceGrade::E0.demoted(), None);
    }

    #[test]
    fn serde_roundtrip_denies_unknown_fields() {
        let c = GradedClaim::new(
            "c.id",
            EvidenceGrade::E3,
            vec![a(&h('a'), "dsse"), a(&h('b'), "testlog")],
        )
        .unwrap();
        let j = serde_json::to_string(&c).unwrap();
        let back: GradedClaim = serde_json::from_str(&j).unwrap();
        assert_eq!(c, back);
        let bad = r#"{"claim_id":"x","grade":"E0","artifacts":[],"rogue":1}"#;
        let r: Result<GradedClaim, _> = serde_json::from_str(bad);
        assert!(r.is_err());
    }

    #[test]
    fn serde_grade_variants_use_stable_tags() {
        let s = serde_json::to_string(&EvidenceGrade::E3).unwrap();
        assert_eq!(s, "\"E3\"");
    }
}
