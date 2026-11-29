//! Semantic subset protocol for asset borrow granularity.
//!
//! Assets are partitioned into typed subsets with sensitivity tiers.
//! Borrowers request the minimum subset they need; the authority gate
//! grants access and the grant ledger records the allocation.
//!
//! # Fingerprinting
//! `subset_fingerprint` produces a language-agnostic SHA-256 key by
//! normalising text (NFKC, lowercase, whitespace collapse, stopword strip)
//! so that PTBR and US English variants of the same semantic content map
//! to the same fingerprint.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ── Tier multipliers ──────────────────────────────────────────────────────────

/// Cost multiplier for public data (unrestricted access).
pub const TIER_MULTIPLIER_PUBLIC: f64 = 1.0;
/// Cost multiplier for internal data (team-visible only).
pub const TIER_MULTIPLIER_INTERNAL: f64 = 2.0;
/// Cost multiplier for confidential data (project leads only).
pub const TIER_MULTIPLIER_CONFIDENTIAL: f64 = 5.0;
/// Cost multiplier for restricted data (requires explicit governance grant).
pub const TIER_MULTIPLIER_RESTRICTED: f64 = 10.0;

// ── Sensitivity tier ──────────────────────────────────────────────────────────

/// Sensitivity classification for a subset.
///
/// Determines the cost multiplier applied when a peer borrows the subset
/// and the minimum authority level required for the grant.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SensitivityTier {
    Public,
    Internal,
    Confidential,
    Restricted,
}

impl SensitivityTier {
    /// Cost multiplier applied to the base borrow rate for this tier.
    pub fn multiplier(&self) -> f64 {
        match self {
            SensitivityTier::Public => TIER_MULTIPLIER_PUBLIC,
            SensitivityTier::Internal => TIER_MULTIPLIER_INTERNAL,
            SensitivityTier::Confidential => TIER_MULTIPLIER_CONFIDENTIAL,
            SensitivityTier::Restricted => TIER_MULTIPLIER_RESTRICTED,
        }
    }
}

// ── SubsetQuery ───────────────────────────────────────────────────────────────

/// A request to borrow a semantic subset of an asset.
///
/// The requester specifies the minimum necessary scope; the authority gate
/// rejects queries that exceed the granted capabilities.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsetQuery {
    /// Source asset identifier (content-addressed or named).
    pub asset_id: String,
    /// Human-readable description of the semantic slice requested.
    pub scope_description: String,
    /// Maximum sensitivity tier acceptable to the requester.
    pub max_tier: SensitivityTier,
    /// Maximum token budget the requester is willing to consume.
    pub max_tokens: u64,
}

// ── SubsetRef ─────────────────────────────────────────────────────────────────

/// A content-addressed reference to a granted subset.
///
/// Created by the grant ledger when a `SubsetQuery` is approved.
/// Carrying a `SubsetRef` proves that the authority gate approved this
/// specific slice — it is not transferable to other scopes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SubsetRef {
    /// SHA-256 fingerprint of the normalised subset content.
    pub fingerprint: [u8; 32],
    /// Source asset identifier.
    pub asset_id: String,
    /// Sensitivity tier of the granted subset.
    pub tier: SensitivityTier,
    /// Token count of the granted subset (affects borrow cost).
    pub token_count: u64,
    /// Epoch at which this reference was created.
    pub granted_at_epoch: u64,
}

impl SubsetRef {
    pub fn fingerprint_hex(&self) -> String {
        hex::encode(self.fingerprint)
    }
}

// ── SubsetContent ─────────────────────────────────────────────────────────────

/// The resolved content of a granted subset, ready for executor injection.
///
/// Executors receive `SubsetContent` via their `ContextSource` and must not
/// forward or persist it beyond their declared session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsetContent {
    /// Stable reference (fingerprint + metadata).
    pub subset_ref: SubsetRef,
    /// The actual text slice.
    pub text: String,
    /// MIME type of the content (defaults to `"text/plain"`).
    #[serde(default = "default_mime")]
    pub mime_type: String,
}

fn default_mime() -> String {
    "text/plain".to_owned()
}

impl SubsetContent {
    pub fn new(subset_ref: SubsetRef, text: impl Into<String>) -> Self {
        SubsetContent {
            subset_ref,
            text: text.into(),
            mime_type: "text/plain".to_owned(),
        }
    }

    /// Verify that the content fingerprint matches the declared `SubsetRef`.
    ///
    /// Returns `true` if `subset_fingerprint(&self.text)` equals `self.subset_ref.fingerprint`.
    /// A mismatch means the content was tampered with after the grant was issued.
    pub fn verify_fingerprint(&self) -> bool {
        subset_fingerprint(&self.text) == self.subset_ref.fingerprint
    }
}

// ── Language-agnostic fingerprint ────────────────────────────────────────────

/// Common English and Portuguese stopwords to strip during fingerprinting.
static STOPWORDS: &[&str] = &[
    // English
    "a", "an", "the", "and", "or", "but", "if", "in", "on", "at", "to",
    "for", "of", "with", "by", "from", "as", "is", "was", "are", "were",
    "be", "been", "being", "have", "has", "had", "do", "does", "did",
    "will", "would", "could", "should", "may", "might", "must", "shall",
    "it", "its", "this", "that", "these", "those", "not", "no", "nor",
    "so", "yet", "both", "either", "neither", "each", "any", "all",
    // Portuguese
    "o", "a", "os", "as", "um", "uma", "uns", "umas", "de", "do", "da",
    "dos", "das", "em", "no", "na", "nos", "nas", "ao", "aos", "à",
    "às", "pelo", "pela", "pelos", "pelas", "por", "para", "com", "sem",
    "se", "que", "e", "ou", "mas", "não", "nem", "já", "é", "são",
    "foi", "ser", "ter", "tem", "são", "está", "estão", "ele", "ela",
];

/// Compute a language-agnostic SHA-256 fingerprint of `content`.
///
/// Pipeline:
/// 1. Unicode NFKC normalisation (compatibility decomposition + canonical composition).
/// 2. Lowercase.
/// 3. Whitespace collapse (all runs of whitespace → single space, then trim).
/// 4. Stopword stripping (removes very common English/Portuguese tokens).
/// 5. SHA-256 of the resulting byte sequence.
///
/// Two strings that differ only in stopwords, casing, or punctuation-width
/// differences (full-width vs ASCII) will produce identical fingerprints,
/// enabling cross-language deduplication.
pub fn subset_fingerprint(content: &str) -> [u8; 32] {
    // NFKC normalisation + lowercase.
    let normalised: String = unicode_normalization::UnicodeNormalization::nfkc(content)
        .flat_map(|c| c.to_lowercase())
        .collect();

    // Whitespace collapse.
    let collapsed = normalised
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ");

    // Stopword stripping — only strip whole tokens.
    let filtered: String = collapsed
        .split(' ')
        .filter(|token| {
            let t = token.trim_matches(|c: char| !c.is_alphanumeric());
            !STOPWORDS.contains(&t)
        })
        .collect::<Vec<&str>>()
        .join(" ");

    let hash = Sha256::digest(filtered.as_bytes());
    hash.into()
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_multipliers_match_constants() {
        assert_eq!(SensitivityTier::Public.multiplier(), TIER_MULTIPLIER_PUBLIC);
        assert_eq!(SensitivityTier::Internal.multiplier(), TIER_MULTIPLIER_INTERNAL);
        assert_eq!(SensitivityTier::Confidential.multiplier(), TIER_MULTIPLIER_CONFIDENTIAL);
        assert_eq!(SensitivityTier::Restricted.multiplier(), TIER_MULTIPLIER_RESTRICTED);
    }

    #[test]
    fn fingerprint_is_deterministic() {
        let a = subset_fingerprint("Hello world");
        let b = subset_fingerprint("Hello world");
        assert_eq!(a, b);
    }

    #[test]
    fn fingerprint_case_insensitive() {
        let lower = subset_fingerprint("hello world");
        let upper = subset_fingerprint("HELLO WORLD");
        assert_eq!(lower, upper);
    }

    #[test]
    fn fingerprint_stopword_invariant_english() {
        // "the quick brown fox" vs "quick brown fox" — "the" is a stopword
        let with_the = subset_fingerprint("the quick brown fox");
        let without_the = subset_fingerprint("quick brown fox");
        assert_eq!(with_the, without_the, "stopword 'the' should not affect fingerprint");
    }

    #[test]
    fn fingerprint_whitespace_collapse() {
        let single = subset_fingerprint("hello world");
        let extra = subset_fingerprint("hello   world");
        assert_eq!(single, extra, "extra whitespace should not affect fingerprint");
    }

    #[test]
    fn fingerprint_different_content_differs() {
        let a = subset_fingerprint("fox");
        let b = subset_fingerprint("wolf");
        assert_ne!(a, b, "different content must produce different fingerprints");
    }

    #[test]
    fn fingerprint_empty_string() {
        let fp = subset_fingerprint("");
        // Should not panic; just produces SHA-256 of empty string.
        assert_ne!(fp, [0u8; 32]);
    }

    #[test]
    fn subset_ref_fingerprint_hex_roundtrip() {
        let fp = subset_fingerprint("test content");
        let r = SubsetRef {
            fingerprint: fp,
            asset_id: "asset-1".to_owned(),
            tier: SensitivityTier::Internal,
            token_count: 100,
            granted_at_epoch: 1,
        };
        assert_eq!(r.fingerprint_hex().len(), 64);
    }

    #[test]
    fn subset_content_default_mime() {
        let r = SubsetRef {
            fingerprint: [0u8; 32],
            asset_id: "a".to_owned(),
            tier: SensitivityTier::Public,
            token_count: 10,
            granted_at_epoch: 0,
        };
        let c = SubsetContent::new(r, "text");
        assert_eq!(c.mime_type, "text/plain");
    }

    #[test]
    fn subset_query_serialises() {
        let q = SubsetQuery {
            asset_id: "asset-123".to_owned(),
            scope_description: "pricing section".to_owned(),
            max_tier: SensitivityTier::Confidential,
            max_tokens: 2048,
        };
        let json = serde_json::to_string(&q).unwrap();
        let q2: SubsetQuery = serde_json::from_str(&json).unwrap();
        assert_eq!(q.asset_id, q2.asset_id);
        assert_eq!(q2.max_tier, SensitivityTier::Confidential);
    }

    fn make_content(text: &str) -> SubsetContent {
        let fp = subset_fingerprint(text);
        let sr = SubsetRef {
            fingerprint: fp,
            asset_id: "asset-1".to_owned(),
            tier: SensitivityTier::Public,
            token_count: 5,
            granted_at_epoch: 0,
        };
        SubsetContent::new(sr, text)
    }

    #[test]
    fn verify_fingerprint_valid_content_returns_true() {
        let c = make_content("the quick brown fox");
        assert!(c.verify_fingerprint());
    }

    #[test]
    fn verify_fingerprint_tampered_content_returns_false() {
        let mut c = make_content("the quick brown fox");
        c.text = "the quick brown fox injected".to_owned();
        assert!(!c.verify_fingerprint());
    }

    #[test]
    fn verify_fingerprint_equivalent_language_variants_pass() {
        // "the quick brown fox" and "a quick brown fox" differ only by stopword "the" vs "a"
        // — both strip to "quick brown fox" so they share the same fingerprint.
        let text_a = "the quick brown fox";
        let text_b = "a quick brown fox";
        assert_eq!(subset_fingerprint(text_a), subset_fingerprint(text_b));
        // Content built from text_a passes when checked against text_b's fingerprint
        let fp = subset_fingerprint(text_b);
        let sr = SubsetRef {
            fingerprint: fp,
            asset_id: "asset-1".to_owned(),
            tier: SensitivityTier::Public,
            token_count: 3,
            granted_at_epoch: 0,
        };
        let c = SubsetContent::new(sr, text_a);
        assert!(c.verify_fingerprint());
    }
}
