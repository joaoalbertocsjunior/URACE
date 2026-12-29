//! Language-agnostic stopword filtering for text fingerprinting and keyword extraction.
//!
//! # Design
//! Zero hardcoded word lists in URACE's code.  Stopwords come entirely from
//! the `stop-words` crate (which bundles lists for every language it
//! supports) and language detection from [`whatlang`] (69 natural languages).
//!
//! The filtering layer is gated: if detection confidence falls below
//! `RELIABLE_THRESHOLD` the system falls back to the full multi-language union,
//! ensuring a failed or ambiguous detection never silently degrades the
//! semantic quality of fingerprints or keyword sets.
//!
//! # Usage
//! ```rust
//! use urace_types::Stopwords;
//!
//! // All languages — correct default for mixed/unknown-language P2P content
//! let sw = Stopwords::default();
//! assert!(!sw.is_empty());
//!
//! // Auto-detect from sample text, fall back to all if detection is unreliable
//! let sw = Stopwords::detect_from("the quick brown fox jumps over the lazy dog");
//! assert!(sw.contains("the"));
//! assert!(!sw.contains("executor"));
//!
//! // Specific ISO 639-1 code
//! let sw = Stopwords::for_code("pt");
//! assert!(sw.contains("de"));
//! ```

use std::collections::HashSet;

/// Below this confidence (0.0–1.0) detection is treated as unreliable and the
/// system falls back to the full multi-language union.  Keeps fingerprints
/// stable on short, ambiguous, or mixed-language feature descriptions.
const RELIABLE_THRESHOLD: f64 = 0.65;

// ── Stopwords ────────────────────────────────────────────────────────────────

/// A stopword set for text fingerprinting and keyword extraction.
///
/// Built entirely from external crate data — no word lists in URACE source.
/// [`default()`](Stopwords::default) loads the union of **all** languages
/// supported by the `stop-words` crate, which is the safest choice when input
/// language is unknown (P2P ledger content can arrive from any peer).
#[derive(Clone)]
pub struct Stopwords {
    words: HashSet<String>,
}

impl Default for Stopwords {
    fn default() -> Self {
        Self::all_languages()
    }
}

impl Stopwords {
    /// Union of stopwords across every language in the `stop-words` crate.
    ///
    /// This is the safest choice for unknown or mixed-language content.
    /// Slightly more aggressive filtering (more words removed) but ensures
    /// language-neutral fingerprints and keyword sets.
    pub fn all_languages() -> Self {
        let mut words = HashSet::new();
        for &code in stop_words::available_languages() {
            if let Some(list) = stop_words::lookup(code) {
                words.extend(list.iter().map(|&w| w.to_owned()));
            }
        }
        Self { words }
    }

    /// Detect language from `text` using [`whatlang`] and return matching
    /// stopwords.  Falls back to [`all_languages()`](Self::all_languages) when:
    /// - detection confidence is below `RELIABLE_THRESHOLD` (0.65)
    /// - the detected language has no entry in the `stop-words` crate
    ///
    /// This gate prevents unreliable detections from producing bad fingerprints.
    pub fn detect_from(text: &str) -> Self {
        if let Some(info) = whatlang::detect(text) {
            if info.is_reliable() && info.confidence() >= RELIABLE_THRESHOLD {
                let iso1 = whatlang_to_iso639_1(info.lang().code());
                if let Some(list) = stop_words::lookup(iso1) {
                    if !list.is_empty() {
                        let words = list.iter().map(|&w| w.to_owned()).collect();
                        return Self { words };
                    }
                }
            }
        }
        // Fallback: all languages — never degrades to zero filtering
        Self::all_languages()
    }

    /// Stopwords for a specific ISO 639-1 code (e.g., `"en"`, `"pt"`, `"zh"`).
    ///
    /// Returns [`all_languages()`](Self::all_languages) if the code is unknown
    /// or has no stopword data — safe fallback ensures filtering is never lost.
    pub fn for_code(code: &str) -> Self {
        if let Some(list) = stop_words::lookup(code) {
            if !list.is_empty() {
                let words = list.iter().map(|&w| w.to_owned()).collect();
                return Self { words };
            }
        }
        Self::all_languages()
    }

    /// Extend this set with caller-supplied domain noise words.
    pub fn with_domain_words(mut self, words: &[&str]) -> Self {
        for &w in words {
            self.words.insert(w.to_owned());
        }
        self
    }

    /// Returns `true` if `word` (already lowercased) is a stopword.
    pub fn contains(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    /// Total number of unique stopwords in this set.
    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// All language codes currently supported by the underlying `stop-words` crate.
    pub fn supported_codes() -> &'static [&'static str] {
        stop_words::available_languages()
    }
}

// ── Language code mapping ────────────────────────────────────────────────────

/// Map whatlang's ISO 639-3 three-letter codes to ISO 639-1 two-letter codes
/// that the `stop-words` crate uses.  Unmapped codes are returned as-is so the
/// caller can try them directly (some crates accept either form).
fn whatlang_to_iso639_1(code: &str) -> &str {
    match code {
        "eng" => "en",
        "por" => "pt",
        "fra" => "fr",
        "deu" => "de",
        "spa" => "es",
        "ita" => "it",
        "rus" => "ru",
        "ara" => "ar",
        "jpn" => "ja",
        "kor" => "ko",
        "cmn" => "zh",
        "nld" => "nl",
        "swe" => "sv",
        "nob" => "no",
        "fin" => "fi",
        "dan" => "da",
        "pol" => "pl",
        "tur" => "tr",
        "ces" => "cs",
        "hun" => "hu",
        "ron" => "ro",
        "ell" => "el",
        "ukr" => "uk",
        "cat" => "ca",
        "slk" => "sk",
        "hrv" => "hr",
        "ind" => "id",
        "hin" => "hi",
        "ben" => "bn",
        "vie" => "vi",
        "tha" => "th",
        "heb" => "he",
        "fas" => "fa",
        "msa" => "ms",
        "srp" => "sr",
        "bul" => "bg",
        "slv" => "sl",
        "lit" => "lt",
        "lav" => "lv",
        "est" => "et",
        "afr" => "af",
        "glg" => "gl",
        "bel" => "be",
        "mkd" => "mk",
        "aze" => "az",
        "kaz" => "kk",
        "tgl" => "tl",
        "mar" => "mr",
        "pan" => "pa",
        "urd" => "ur",
        "tam" => "ta",
        "tel" => "te",
        "kan" => "kn",
        "mal" => "ml",
        "mya" => "my",
        "nep" => "ne",
        "sin" => "si",
        "kat" => "ka",
        "amh" => "am",
        "yor" => "yo",
        "som" => "so",
        "zul" => "zu",
        "yid" => "yi",
        "epo" => "eo",
        "lat" => "la",
        "jav" => "jv",
        "sna" => "sn",
        // pass-through: try the 3-letter code directly
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_is_non_empty() {
        let sw = Stopwords::all_languages();
        assert!(!sw.is_empty(), "all_languages should not be empty");
        // Should have hundreds of words across many languages
        assert!(sw.len() > 50, "expected many stopwords, got {}", sw.len());
    }

    #[test]
    fn all_languages_covers_common_en_words() {
        let sw = Stopwords::all_languages();
        assert!(sw.contains("the"), "should contain EN 'the'");
        assert!(sw.contains("and"), "should contain EN 'and'");
        assert!(sw.contains("for"), "should contain EN 'for'");
    }

    #[test]
    fn default_equals_all_languages() {
        let default = Stopwords::default();
        let all = Stopwords::all_languages();
        assert_eq!(default.len(), all.len());
    }

    #[test]
    fn detect_from_english_text() {
        let sw = Stopwords::detect_from(
            "the quick brown fox jumps over the lazy dog and the sun shines brightly",
        );
        // Either detected EN (contains "the") or fell back to all (also contains "the")
        assert!(
            sw.contains("the"),
            "should contain 'the' regardless of detection path"
        );
        assert!(!sw.is_empty());
    }

    #[test]
    fn detect_from_short_text_falls_back_safely() {
        // Very short text — detection likely unreliable, should fall back to all_languages
        let sw = Stopwords::detect_from("hi");
        assert!(
            !sw.is_empty(),
            "fallback should still produce a non-empty set"
        );
    }

    #[test]
    fn for_code_en_known() {
        let sw = Stopwords::for_code("en");
        assert!(sw.contains("the"));
    }

    #[test]
    fn for_code_unknown_falls_back_to_all() {
        let unknown = Stopwords::for_code("xx-not-a-language");
        let all = Stopwords::all_languages();
        // Falls back to all_languages, so same length
        assert_eq!(unknown.len(), all.len());
    }

    #[test]
    fn with_domain_words_extends_set() {
        let sw = Stopwords::for_code("en").with_domain_words(&["executor", "peer"]);
        assert!(sw.contains("executor"));
        assert!(sw.contains("peer"));
        assert!(sw.contains("the")); // base still present
    }

    #[test]
    fn excludes_content_words() {
        let sw = Stopwords::all_languages();
        for word in ["executor", "peer", "ledger", "governance", "urace"] {
            assert!(!sw.contains(word), "{word} should NOT be a stopword");
        }
    }

    #[test]
    fn supported_codes_non_empty() {
        assert!(!Stopwords::supported_codes().is_empty());
    }
}
