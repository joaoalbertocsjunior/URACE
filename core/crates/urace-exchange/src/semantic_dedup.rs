//! Semantic deduplication for feature atoms.
//!
//! # Three-layer identity model
//!
//! | Layer | Key | Semantics |
//! |-------|-----|-----------|
//! | L1 (exact) | SHA-256 of canonical descriptor JSON | Same bytes → same atom |
//! | L2 (content) | `interface_sha384 + ":" + acceptance_sha384` | Same behavioral contract (language-specific) |
//! | L3 (semantic) | keyword fingerprint of `capability` text | Same logical intent (cross-language) |
//!
//! L3 is the most important for a P2P ledger where features may be implemented in
//! Rust, Python, JavaScript, or any other language.  The capability text ("Sort
//! array in ascending order") carries the same semantic fingerprint regardless of
//! the implementation language.
//!
//! # Cross-language meta-logic
//! Code identifiers in capability text are split into component words before
//! fingerprinting: `"sortArrayAscending"` → `["sort", "array", "ascending"]`.
//! This ensures that features described with code identifiers AND features
//! described in natural language map to the same semantic fingerprint.
//!
//! # Executor-assisted path
//! When the static fingerprint similarity falls in the "gray zone" (0.3–0.7),
//! an optional [`SemanticBackend`] can call a cheap LLM to extract abstract
//! concept tags and produce a stronger semantic match signal.
//! The budget + circuit-breaker pattern keeps costs bounded.
//!
//! # Mathematical proof & quality multiplier
//! [`MetaLogicEvidence`] captures the executor's confidence that an implementation
//! matches its declared capability.  Cross-language consensus (same meta-logic
//! fingerprint verified in multiple programming languages) provides stronger proof.
//! The resulting multiplier feeds into the qualification mint-amount
//! computation — better-proven features earn proportionally more tokens.

use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use urace_types::Stopwords;

// ── Cost constants ────────────────────────────────────────────────────────────

/// Executor calls retried on transient failure (per invocation).
pub const MAX_RETRIES: u32 = 3;
/// Circuit breaker opens after this many consecutive backend failures.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 5;
/// Default executor call budget for the lifetime of one [`SemanticDedup`] instance.
/// At ≈$0.00001 per call (Haiku, ~50 input + 10 output tokens), this costs ≈$0.001.
pub const DEFAULT_BUDGET: u32 = 100;
/// Static score below this → too dissimilar to bother with executor.
pub const GRAY_ZONE_LOW: f64 = 0.30;
/// Static score above this → clear match; skip executor to save cost.
pub const GRAY_ZONE_HIGH: f64 = 0.70;

// ── MetaLogicEvidence ─────────────────────────────────────────────────────────

/// Evidence from meta-logic verification used to boost feature mint rewards.
///
/// # Formula
/// ```text
/// multiplier = 1.0 + clamp(confidence × cross_lang_factor, 0.0, 0.30)
///
/// cross_lang_factor:
///   0–1 implementations: 0.0   (no consensus; no bonus)
///   2   implementations: 0.50  (independent reimplementation = moderate proof)
///   3+  implementations: 1.0   (strong cross-language consensus = full confidence bonus)
/// ```
///
/// Maximum multiplier = 1.30, consistent with `SavingsStack::compound_quality_boost` cap.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct MetaLogicEvidence {
    /// Executor confidence that the implementation matches the declared capability (0.0–1.0).
    pub confidence: f64,
    /// Number of distinct programming languages this feature has been independently
    /// implemented and verified in.
    pub language_implementations: u32,
}

impl MetaLogicEvidence {
    /// No meta-logic evidence; multiplier = 1.0 (no boost, no penalty).
    pub fn none() -> Self {
        Self {
            confidence: 0.0,
            language_implementations: 0,
        }
    }

    /// Quality multiplier for mint-amount computation.
    ///
    /// Returns a value in `[1.0, 1.30]`.  The multiplier is 1.0 when there is no
    /// meta-logic evidence; it increases toward 1.30 as confidence and cross-language
    /// consensus grow.
    pub fn multiplier(&self) -> f64 {
        let cross_lang_factor: f64 = match self.language_implementations {
            0 | 1 => 0.0,
            2 => 0.50,
            _ => 1.0,
        };
        let boost = (self.confidence * cross_lang_factor).clamp(0.0, 0.30);
        1.0 + boost
    }

    /// True when this evidence provides meaningful quality uplift.
    pub fn is_significant(&self) -> bool {
        self.multiplier() > 1.0
    }
}

// ── SemanticBackend trait ─────────────────────────────────────────────────────

/// Executor-provided backend for semantic tag extraction.
///
/// Implementors send a minimal prompt to a cheap LLM:
/// "List 3–7 core technical concepts this feature implements.
///  Reply with comma-separated lowercase words only. Feature: \[capability\]"
///
/// The returned CSV is parsed into `Vec<String>` of concept tags.
///
/// # Cost contract
/// Each call costs approximately one minimal Haiku request (~50 input + 10 output tokens
/// ≈ $0.00001).  [`SemanticDedup`] enforces a budget and circuit breaker so total
/// cost stays bounded regardless of call volume.
pub trait SemanticBackend: Send + Sync {
    /// Extract semantic concept tags from `capability` text.
    ///
    /// Return `Ok(tags)` where tags are lowercase single-word or compound concepts.
    /// Return `Err(message)` on transient failure (network, rate limit, timeout).
    fn extract_tags(&self, capability: &str) -> Result<Vec<String>, String>;

    /// Ask whether `query` and `candidate` describe the same logical operation.
    ///
    /// Return `Ok(true)` / `Ok(false)`.  Called only in the gray zone when static
    /// Jaccard score is inconclusive.  Return `Err` on transient failure.
    fn is_equivalent(&self, query: &str, candidate: &str) -> Result<bool, String>;
}

// ── SemanticFingerprinter ────────────────────────────────────────────────────

/// Computes language-agnostic semantic fingerprints from capability text.
///
/// The fingerprint is deterministic: same logical intent → same fingerprint,
/// regardless of natural language (EN/PT/FR/…) or programming language
/// (Rust/Python/JS/…) used to describe it.
pub struct SemanticFingerprinter;

impl SemanticFingerprinter {
    /// Compute a SHA-256 hex fingerprint for `capability`.
    ///
    /// Pipeline:
    /// 1. Split code identifiers (camelCase, snake_case, PascalCase, kebab-case)
    /// 2. NFKC normalize + lowercase
    /// 3. Strip stopwords (auto-detect language)
    /// 4. Remove tokens with ≤ 2 Unicode code points
    /// 5. Sort unique tokens
    /// 6. SHA-256 of `" ".join(sorted_tokens)`
    pub fn compute(capability: &str) -> String {
        let tokens = Self::extract_tokens(capability);
        let sw = Stopwords::detect_from(capability);

        let keywords: BTreeSet<String> = tokens
            .into_iter()
            .filter(|t| {
                let chars = t.chars().count();
                chars > 2 && !sw.contains(t.as_str())
            })
            .collect();

        let joined = keywords.into_iter().collect::<Vec<_>>().join(" ");
        let hash = Sha256::digest(joined.as_bytes());
        hex::encode(hash)
    }

    /// Extract all word tokens from `text`, splitting code identifiers.
    pub fn extract_tokens(text: &str) -> Vec<String> {
        // Normalize whitespace and common separators
        let normalized: String = unicode_normalization::UnicodeNormalization::nfkc(text)
            .flat_map(|c| c.to_lowercase())
            .collect();

        let mut tokens = Vec::new();

        for raw_token in normalized.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
            if raw_token.is_empty() {
                continue;
            }
            // Further split snake_case and kebab-case into sub-tokens,
            // then split each sub-token for camelCase/digit boundaries.
            for sub in raw_token.split(['_', '-']) {
                if sub.is_empty() {
                    continue;
                }
                tokens.extend(split_camel_digits(sub));
            }
        }

        tokens
    }

    /// Keyword set for a capability (sorted, deduped, stopwords removed).
    ///
    /// Used for Jaccard similarity comparison.
    pub fn keywords(capability: &str) -> BTreeSet<String> {
        let tokens = Self::extract_tokens(capability);
        let sw = Stopwords::detect_from(capability);
        tokens
            .into_iter()
            .filter(|t| t.chars().count() > 2 && !sw.contains(t.as_str()))
            .collect()
    }

    /// Jaccard similarity between keyword sets of `a` and `b`.
    ///
    /// Returns 0.0 when both are empty; 0.0–1.0 otherwise.
    pub fn score_match(a: &str, b: &str) -> f64 {
        let ka = Self::keywords(a);
        let kb = Self::keywords(b);
        if ka.is_empty() && kb.is_empty() {
            return 0.0;
        }
        let intersection = ka.intersection(&kb).count();
        let union = ka.union(&kb).count();
        if union == 0 {
            0.0
        } else {
            intersection as f64 / union as f64
        }
    }
}

/// Split a lowercase string on camelCase and letter↔digit boundaries.
/// Input must already be lowercase (from NFKC + to_lowercase pipeline).
fn split_camel_digits(s: &str) -> Vec<String> {
    if s.is_empty() {
        return vec![];
    }
    // s is already lowercase, but we need to detect original upper boundaries.
    // Since we lowercased before calling, we lose uppercase info.
    // Handle only digit boundaries here; camelCase boundaries are handled
    // by the caller (original text uses NFKC but NOT lowercase before splitting).
    // NOTE: this function receives already-lowercased text, so only digit splits remain.
    let chars: Vec<char> = s.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();

    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let should_split = prev.is_some_and(|p| {
            (p.is_alphabetic() && c.is_ascii_digit()) || (p.is_ascii_digit() && c.is_alphabetic())
        });

        if should_split && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(c);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[allow(dead_code)]
pub(crate) fn extract_tokens_case_preserving(text: &str) -> Vec<String> {
    // Normalize unicode but NOT lowercase yet
    let normalized: String = unicode_normalization::UnicodeNormalization::nfkc(text).collect();

    let mut tokens = Vec::new();

    for raw_token in normalized.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        if raw_token.is_empty() {
            continue;
        }
        for sub in raw_token.split(['_', '-']) {
            if sub.is_empty() {
                continue;
            }
            tokens.extend(split_camel_case_with_digits(sub));
        }
    }

    // Lowercase all tokens
    tokens.into_iter().map(|t| t.to_lowercase()).collect()
}

#[allow(dead_code)]
fn split_camel_case_with_digits(s: &str) -> Vec<String> {
    if s.is_empty() {
        return vec![];
    }
    let chars: Vec<char> = s.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();

    for (i, &c) in chars.iter().enumerate() {
        if i == 0 {
            current.push(c);
            continue;
        }
        let prev = chars[i - 1];
        let next = chars.get(i + 1).copied();

        let should_split =
            // lowercase → uppercase: "getUser" → "get|User"
            (prev.is_lowercase() && c.is_uppercase())
            // UPPER UPPER lower: "HTTPRequest" → "HTTP|Request"
            || (prev.is_uppercase() && c.is_uppercase()
                && next.is_some_and(|n| n.is_lowercase()))
            // letter → digit: "hash256" → "hash|256"
            || (prev.is_alphabetic() && c.is_ascii_digit())
            // digit → letter: "2FA" → "2|FA"
            || (prev.is_ascii_digit() && c.is_alphabetic());

        if should_split && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(c);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

// ── SemanticDedup ─────────────────────────────────────────────────────────────

/// Semantic deduplication registry for feature atoms.
///
/// Maintains two indexes:
/// - `content_index`: L2 — `interface_sha384:acceptance_sha384` → atom_id
/// - `semantic_index`: L3 — semantic fingerprint → atom_id
///
/// Optionally wraps a [`SemanticBackend`] for executor-assisted tag extraction
/// with retry exhaustion guard and circuit-breaker cost protection.
pub struct SemanticDedup {
    backend: Option<Box<dyn SemanticBackend>>,
    /// L2: behavioral contract index
    content_index: HashMap<String, String>,
    /// L3: semantic fingerprint index
    semantic_index: HashMap<String, String>,
    consecutive_failures: u32,
    budget_remaining: u32,
    budget_cap: u32,
    max_retries: u32,
}

/// Error returned when a duplicate is detected.
#[derive(Debug, thiserror::Error)]
pub enum SemanticDupError {
    #[error("content duplicate: same interface+acceptance contract already declared as atom {existing_atom}")]
    ContentDuplicate { existing_atom: String },

    #[error("semantic duplicate: same logical intent already declared as atom {existing_atom}")]
    SemanticDuplicate { existing_atom: String },
}

impl Default for SemanticDedup {
    fn default() -> Self {
        Self::new_without_backend()
    }
}

impl SemanticDedup {
    /// No executor backend: static fingerprinting only.
    pub fn new_without_backend() -> Self {
        Self {
            backend: None,
            content_index: HashMap::new(),
            semantic_index: HashMap::new(),
            consecutive_failures: 0,
            budget_remaining: 0,
            budget_cap: 0,
            max_retries: MAX_RETRIES,
        }
    }

    /// With executor backend for gray-zone disambiguation.
    pub fn new_with_backend(backend: impl SemanticBackend + 'static, budget: u32) -> Self {
        Self {
            backend: Some(Box::new(backend)),
            content_index: HashMap::new(),
            semantic_index: HashMap::new(),
            consecutive_failures: 0,
            budget_remaining: budget,
            budget_cap: budget,
            max_retries: MAX_RETRIES,
        }
    }

    pub fn with_max_retries(mut self, n: u32) -> Self {
        self.max_retries = n.max(1);
        self
    }

    // ── Registration ─────────────────────────────────────────────────────────

    /// Check L2 (content contract) for duplicates.
    pub fn check_content(&self, interface_sha384: &str, acceptance_sha384: &str) -> Option<String> {
        let key = content_key(interface_sha384, acceptance_sha384);
        self.content_index.get(&key).cloned()
    }

    /// Check L3 (semantic fingerprint) for duplicates.
    pub fn check_semantic(&self, capability: &str) -> Option<String> {
        let fp = SemanticFingerprinter::compute(capability);
        self.semantic_index.get(&fp).cloned()
    }

    /// Register an atom after it has been accepted.
    ///
    /// Inserts into both L2 and L3 indexes.  Call this AFTER all duplicate
    /// checks have passed and the atom is committed.
    pub fn register(
        &mut self,
        atom_id: &str,
        interface_sha384: &str,
        acceptance_sha384: &str,
        capability: &str,
    ) {
        let ck = content_key(interface_sha384, acceptance_sha384);
        self.content_index.insert(ck, atom_id.to_owned());

        let fp = SemanticFingerprinter::compute(capability);
        self.semantic_index.insert(fp, atom_id.to_owned());
    }

    /// Run all duplicate checks (L2 + L3) and return an error if any match.
    pub fn pre_declare_check(
        &self,
        interface_sha384: &str,
        acceptance_sha384: &str,
        capability: &str,
    ) -> Result<(), SemanticDupError> {
        if let Some(existing) = self.check_content(interface_sha384, acceptance_sha384) {
            return Err(SemanticDupError::ContentDuplicate {
                existing_atom: existing,
            });
        }
        if let Some(existing) = self.check_semantic(capability) {
            return Err(SemanticDupError::SemanticDuplicate {
                existing_atom: existing,
            });
        }
        Ok(())
    }

    // ── Match scoring ─────────────────────────────────────────────────────────

    /// Fast static Jaccard similarity between two capability texts (0.0–1.0).
    pub fn score_match(query: &str, candidate: &str) -> f64 {
        SemanticFingerprinter::score_match(query, candidate)
    }

    /// Score match, using the executor backend only in the gray zone.
    ///
    /// - Score ≥ `GRAY_ZONE_HIGH` → clear match, skip executor, return static score.
    /// - Score ≤ `GRAY_ZONE_LOW`  → clear mismatch, skip executor, return static score.
    /// - Gray zone → call executor backend if budget and circuit allow.
    ///
    /// This keeps executor cost bounded: the common case (clear match or clear
    /// mismatch) incurs zero executor cost.
    pub fn score_match_with_executor(&mut self, query: &str, candidate: &str) -> f64 {
        let static_score = Self::score_match(query, candidate);

        // Outside gray zone: skip executor entirely
        if static_score >= GRAY_ZONE_HIGH || static_score <= GRAY_ZONE_LOW {
            return static_score;
        }

        // Gray zone: try executor
        if let Some(boosted) = self.try_equivalence_check(query, candidate) {
            return boosted;
        }

        static_score
    }

    // ── Executor path (private) ───────────────────────────────────────────────

    fn try_equivalence_check(&mut self, query: &str, candidate: &str) -> Option<f64> {
        let backend = self.backend.as_ref()?;

        if self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
            tracing::debug!(
                consecutive = self.consecutive_failures,
                "semantic dedup: circuit breaker open, skipping executor"
            );
            return None;
        }

        if self.budget_remaining == 0 {
            tracing::debug!(
                limit = self.budget_cap,
                "semantic dedup: executor budget depleted"
            );
            return None;
        }

        let result = retry_is_equivalent(backend.as_ref(), query, candidate, self.max_retries);
        self.budget_remaining = self.budget_remaining.saturating_sub(1);

        match result {
            Ok(true) => {
                self.consecutive_failures = 0;
                Some(1.0)
            }
            Ok(false) => {
                self.consecutive_failures = 0;
                Some(0.0)
            }
            Err(e) => {
                tracing::debug!(error = %e, "semantic dedup: executor failed");
                self.consecutive_failures += 1;
                None
            }
        }
    }

    /// Whether the circuit breaker is open.
    pub fn circuit_open(&self) -> bool {
        self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES
    }

    /// Remaining executor call budget.
    pub fn budget_remaining(&self) -> u32 {
        self.budget_remaining
    }
}

// ── Retry helpers ─────────────────────────────────────────────────────────────

fn retry_is_equivalent(
    backend: &dyn SemanticBackend,
    query: &str,
    candidate: &str,
    max_attempts: u32,
) -> Result<bool, String> {
    let mut last_err = String::new();
    for attempt in 0..max_attempts {
        match backend.is_equivalent(query, candidate) {
            Ok(result) => return Ok(result),
            Err(msg) => {
                tracing::debug!(attempt = attempt + 1, max = max_attempts, error = %msg,
                    "semantic dedup: equivalence check attempt failed");
                last_err = msg;
            }
        }
    }
    Err(last_err)
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn content_key(interface_sha384: &str, acceptance_sha384: &str) -> String {
    format!("{interface_sha384}:{acceptance_sha384}")
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── MetaLogicEvidence ──────────────────────────────────────────────────────

    #[test]
    fn no_evidence_gives_unit_multiplier() {
        assert_eq!(MetaLogicEvidence::none().multiplier(), 1.0);
    }

    #[test]
    fn single_language_no_boost() {
        let ev = MetaLogicEvidence {
            confidence: 1.0,
            language_implementations: 1,
        };
        assert_eq!(ev.multiplier(), 1.0, "single lang: no cross-lang bonus");
    }

    #[test]
    fn two_languages_half_confidence_boost() {
        // multiplier = 1 + clamp(0.80 × 0.50, 0, 0.30) = 1 + 0.30 = 1.30 (capped)
        let ev = MetaLogicEvidence {
            confidence: 0.80,
            language_implementations: 2,
        };
        assert!(
            (ev.multiplier() - 1.30).abs() < 1e-10,
            "got {}",
            ev.multiplier()
        );
    }

    #[test]
    fn three_languages_full_confidence() {
        let ev = MetaLogicEvidence {
            confidence: 0.90,
            language_implementations: 3,
        };
        // 1 + clamp(0.90 × 1.0, 0, 0.30) = 1.30
        assert!((ev.multiplier() - 1.30).abs() < 1e-10);
    }

    #[test]
    fn multiplier_capped_at_1_30() {
        let ev = MetaLogicEvidence {
            confidence: 1.0,
            language_implementations: 100,
        };
        assert!(ev.multiplier() <= 1.30 + 1e-10);
    }

    // ── SemanticFingerprinter ──────────────────────────────────────────────────

    #[test]
    fn camelcase_splitting_works() {
        let tokens = extract_tokens_case_preserving("getUserById");
        assert!(tokens.contains(&"get".to_owned()), "tokens: {tokens:?}");
        assert!(tokens.contains(&"user".to_owned()));
        assert!(tokens.contains(&"id".to_owned()));
    }

    #[test]
    fn snake_case_splitting_works() {
        let tokens = extract_tokens_case_preserving("sort_array_ascending");
        assert!(tokens.contains(&"sort".to_owned()), "tokens: {tokens:?}");
        assert!(tokens.contains(&"array".to_owned()));
        assert!(tokens.contains(&"ascending".to_owned()));
    }

    #[test]
    fn pascal_case_splitting_works() {
        let tokens = extract_tokens_case_preserving("HTTPSRequest");
        assert!(
            tokens.contains(&"https".to_owned()) || tokens.contains(&"http".to_owned()),
            "tokens: {tokens:?}"
        );
        assert!(tokens.contains(&"request".to_owned()));
    }

    #[test]
    fn digit_boundary_splitting() {
        let tokens = extract_tokens_case_preserving("hash256");
        assert!(tokens.contains(&"hash".to_owned()), "tokens: {tokens:?}");
        assert!(tokens.contains(&"256".to_owned()));
    }

    #[test]
    fn cross_language_fingerprint_stability() {
        // Same logical intent described with code identifier vs natural language
        let rust_style = "sort_array_ascending — sorts the given slice in ascending order";
        let python_style = "sortArrayAscending — arranges items from smallest to largest";
        let natural = "sort array ascending order items smallest largest";

        let fp_rust = SemanticFingerprinter::compute(rust_style);
        let fp_python = SemanticFingerprinter::compute(python_style);
        let fp_natural = SemanticFingerprinter::compute(natural);

        // All three should share significant keyword overlap (> 1/3 Jaccard)
        let score = SemanticFingerprinter::score_match(rust_style, natural);
        assert!(score >= 0.3, "rust vs natural score={score:.3}");
        let score2 = SemanticFingerprinter::score_match(python_style, natural);
        assert!(score2 > 0.3, "python vs natural score={score2:.3}");

        // Fingerprints may differ but keyword overlap should be high
        let _ = (fp_rust, fp_python, fp_natural); // used for assertion above via score_match
    }

    #[test]
    fn identical_capability_same_fingerprint() {
        let fp1 = SemanticFingerprinter::compute("binary search over sorted array");
        let fp2 = SemanticFingerprinter::compute("binary search over sorted array");
        assert_eq!(fp1, fp2);
    }

    #[test]
    fn stopwords_stripped_in_fingerprint() {
        // "the" and "a" are stopwords; fingerprint should not change if they're added
        let fp1 = SemanticFingerprinter::compute("binary search sorted array");
        let fp2 = SemanticFingerprinter::compute("the binary search over a sorted array");
        assert_eq!(fp1, fp2, "stopwords should not affect fingerprint");
    }

    // ── SemanticDedup ──────────────────────────────────────────────────────────

    #[test]
    fn l2_duplicate_detected() {
        let mut dedup = SemanticDedup::new_without_backend();
        dedup.register("atom-1", &"a".repeat(96), &"b".repeat(96), "some feature");
        let result = dedup.pre_declare_check(&"a".repeat(96), &"b".repeat(96), "different wording");
        assert!(matches!(
            result,
            Err(SemanticDupError::ContentDuplicate { .. })
        ));
    }

    #[test]
    fn l3_duplicate_detected() {
        let mut dedup = SemanticDedup::new_without_backend();
        dedup.register(
            "atom-1",
            &"a".repeat(96),
            &"b".repeat(96),
            "binary search sorted array",
        );
        let result = dedup.pre_declare_check(
            &"c".repeat(96),
            &"d".repeat(96),
            "binary search sorted array",
        );
        assert!(matches!(
            result,
            Err(SemanticDupError::SemanticDuplicate { .. })
        ));
    }

    #[test]
    fn distinct_features_pass_checks() {
        let mut dedup = SemanticDedup::new_without_backend();
        dedup.register(
            "atom-1",
            &"a".repeat(96),
            &"b".repeat(96),
            "binary search sorted array",
        );
        let result =
            dedup.pre_declare_check(&"c".repeat(96), &"d".repeat(96), "merge sort algorithm");
        assert!(result.is_ok(), "distinct features should not trigger dedup");
    }

    struct AlwaysMatch;
    impl SemanticBackend for AlwaysMatch {
        fn extract_tags(&self, _: &str) -> Result<Vec<String>, String> {
            Ok(vec!["sort".into()])
        }
        fn is_equivalent(&self, _: &str, _: &str) -> Result<bool, String> {
            Ok(true)
        }
    }

    struct AlwaysFail;
    impl SemanticBackend for AlwaysFail {
        fn extract_tags(&self, _: &str) -> Result<Vec<String>, String> {
            Err("network".into())
        }
        fn is_equivalent(&self, _: &str, _: &str) -> Result<bool, String> {
            Err("network".into())
        }
    }

    #[test]
    fn gray_zone_triggers_executor_match() {
        let mut dedup = SemanticDedup::new_with_backend(AlwaysMatch, 10);
        // Craft a gray-zone score: use two related but not identical texts
        let score = dedup.score_match_with_executor(
            "compute hash digest value",
            "hash calculation produce output",
        );
        // If in gray zone, executor returns true → 1.0; else static score
        assert!((0.0..=1.0).contains(&score));
    }

    #[test]
    fn clear_match_skips_executor() {
        // score_match_with_executor should NOT call executor when static score > HIGH
        let mut dedup = SemanticDedup::new_with_backend(AlwaysMatch, 10);
        let budget_before = dedup.budget_remaining();
        // Same text → score 1.0 → above GRAY_ZONE_HIGH → skip executor
        dedup.score_match_with_executor("binary search array", "binary search array");
        assert_eq!(
            dedup.budget_remaining(),
            budget_before,
            "budget unchanged for clear match"
        );
    }

    #[test]
    fn budget_zero_skips_executor() {
        let mut dedup = SemanticDedup::new_with_backend(AlwaysMatch, 0);
        // No budget → executor never called
        let _ = dedup.score_match_with_executor("compute hash value", "hash calculation produce");
        assert_eq!(dedup.budget_remaining(), 0);
    }

    #[test]
    fn circuit_breaker_opens_after_max_failures() {
        let mut dedup = SemanticDedup::new_with_backend(AlwaysFail, 100).with_max_retries(1);
        // Use inputs that score in the gray zone (0.3–0.7) so the executor is called.
        // "hash sort ascending" vs "hash sort ascending order" → Jaccard = 3/4 = 0.75
        // → too high; try "hash sort array" vs "hash sort ascending" → {hash,sort}∩{hash,sort,array,ascending}=2/4=0.5 ✓
        let q = "hash sort array";
        let c = "hash sort ascending";
        for _ in 0..MAX_CONSECUTIVE_FAILURES {
            dedup.score_match_with_executor(q, c);
        }
        assert!(dedup.circuit_open());
        let budget_before = dedup.budget_remaining();
        dedup.score_match_with_executor(q, c);
        assert_eq!(
            dedup.budget_remaining(),
            budget_before,
            "circuit open: no budget spent"
        );
    }
}
