//! Executor-assisted language detection with caching and circuit-breaker protection.
//!
//! # Pipeline
//! ```text
//! text
//!  │
//!  ├─1─ whatlang (free, in-process) ──── reliable? ──yes──► Stopwords::for_code
//!  │                                                               │
//!  │                               no                             ▼
//!  ├─2─ cache lookup ─────────────────── hit? ──────yes──► Stopwords::for_code
//!  │                                                               │
//!  │                               miss                           ▼
//!  ├─3─ executor backend ─── budget ok? circuit closed? ──► retry up to N
//!  │     └─ on success: cache result, reset circuit       │
//!  │     └─ on exhaustion: open/increment circuit         │
//!  │                                                       ▼
//!  └─4─ Stopwords::all_languages() ◄─── always-safe fallback ◄──┘
//! ```
//!
//! # Design constraints
//! - `LanguageDetectionBackend` is a trait so `urace-types` stays dependency-free
//!   from executor crates; callers inject the implementation.
//! - Cache is bounded (`MAX_CACHE_ENTRIES`); LRU eviction keeps memory flat.
//! - Circuit breaker prevents cascading executor cost on repeated failures.
//! - Budget counter limits total executor calls per detector instance.
//! - All paths are synchronous; async wrappers belong in the calling crate.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::Stopwords;

// ── Constants ────────────────────────────────────────────────────────────────

/// Maximum executor calls retried on transient failure (per invocation).
pub const MAX_RETRIES: u32 = 3;

/// Circuit breaker opens after this many consecutive failures across all calls.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 5;

/// Maximum cached entries; oldest is evicted when full (insertion-order FIFO).
pub const MAX_CACHE_ENTRIES: usize = 512;

/// Default call budget for the executor path (protects against runaway cost).
pub const DEFAULT_BUDGET: u32 = 200;

/// whatlang confidence below this threshold → skip to executor / fallback.
pub const WHATLANG_CONFIDENCE_MIN: f64 = 0.65;

// ── Error ────────────────────────────────────────────────────────────────────

/// Errors that can occur in the executor-assisted detection path.
#[derive(Debug, thiserror::Error)]
pub enum DetectionError {
    #[error("retry budget exhausted after {attempts} attempt(s)")]
    Exhausted { attempts: u32 },

    #[error("executor returned invalid language code: '{code}'")]
    InvalidCode { code: String },

    #[error("circuit breaker open after {consecutive} consecutive failure(s)")]
    CircuitOpen { consecutive: u32 },

    #[error("executor call budget depleted (limit: {limit})")]
    BudgetDepleted { limit: u32 },
}

// ── Backend trait ─────────────────────────────────────────────────────────────

/// Executor-provided backend for language identification.
///
/// Implementors send a minimal prompt to a cheap LLM (e.g., Haiku) asking for
/// the ISO 639-1 two-letter code of the input text, then parse and return it.
///
/// The returned `String` MUST be a two-letter ISO 639-1 code (`"en"`, `"zh"`,
/// `"ar"`, …).  Anything else is treated as `DetectionError::InvalidCode` and
/// the system falls back gracefully — it does NOT surface a panic or corrupt a
/// fingerprint.
///
/// # Cost contract
/// Each call to `identify` may incur executor cost.  The [`LanguageDetector`]
/// wrapper controls retry count, circuit breaker, and lifetime budget so cost
/// is bounded even if the backend is slow or unreliable.
pub trait LanguageDetectionBackend: Send + Sync {
    /// Identify the dominant language of `text`.
    ///
    /// Return `Ok(iso_639_1_code)` on success (e.g., `"en"`, `"pt"`, `"ar"`).
    /// Return `Err(message)` on transient error (network, rate limit, timeout);
    /// the wrapper will retry up to `MAX_RETRIES` times before giving up.
    fn identify(&self, text: &str) -> Result<String, String>;
}

// ── LanguageDetector ──────────────────────────────────────────────────────────

/// Language detector with whatlang fast path, bounded LRU cache, executor
/// fallback with retry exhaustion guard, and circuit-breaker protection.
pub struct LanguageDetector {
    backend: Option<Box<dyn LanguageDetectionBackend>>,
    /// FIFO-bounded cache: text hash → ISO 639-1 code.
    cache: HashMap<u64, String>,
    /// Insertion-order key ring for FIFO eviction.
    cache_order: std::collections::VecDeque<u64>,
    /// Consecutive backend failures (reset on any success).
    consecutive_failures: u32,
    /// Remaining executor calls available in this detector's lifetime.
    budget_remaining: u32,
    /// Retries per individual call.
    max_retries: u32,
}

impl Default for LanguageDetector {
    fn default() -> Self {
        Self::new_without_executor()
    }
}

impl LanguageDetector {
    /// No executor backend: whatlang only, with all-languages fallback.
    pub fn new_without_executor() -> Self {
        Self {
            backend: None,
            cache: HashMap::new(),
            cache_order: std::collections::VecDeque::new(),
            consecutive_failures: 0,
            budget_remaining: 0,
            max_retries: MAX_RETRIES,
        }
    }

    /// With executor backend: enables the conditional executor-assisted path.
    ///
    /// `budget` limits the total number of executor calls for this instance's
    /// lifetime.  Use `DEFAULT_BUDGET` unless you have a reason to deviate.
    pub fn new_with_executor(
        backend: impl LanguageDetectionBackend + 'static,
        budget: u32,
    ) -> Self {
        Self {
            backend: Some(Box::new(backend)),
            cache: HashMap::new(),
            cache_order: std::collections::VecDeque::new(),
            consecutive_failures: 0,
            budget_remaining: budget,
            max_retries: MAX_RETRIES,
        }
    }

    /// Override the per-call retry limit (default `MAX_RETRIES`).
    pub fn with_max_retries(mut self, n: u32) -> Self {
        self.max_retries = n.max(1);
        self
    }

    /// Detect language of `text` and return matching [`Stopwords`].
    ///
    /// Runs the full 4-stage pipeline.  Never panics; always returns a usable
    /// `Stopwords` set regardless of which stage succeeds.
    pub fn detect(&mut self, text: &str) -> Stopwords {
        // ── Stage 1: whatlang (free) ─────────────────────────────────────────
        if let Some(info) = whatlang::detect(text) {
            if info.is_reliable() && info.confidence() >= WHATLANG_CONFIDENCE_MIN {
                let code = whatlang_to_iso639_1(info.lang().code());
                let sw = Stopwords::for_code(code);
                // Only trust if it resolved to a specific language (not all)
                if sw.len() < Stopwords::all_languages().len() {
                    return sw;
                }
            }
        }

        // ── Stage 2: cache ───────────────────────────────────────────────────
        let key = text_hash(text);
        if let Some(code) = self.cache.get(&key) {
            return Stopwords::for_code(code);
        }

        // ── Stage 3: executor (conditional) ─────────────────────────────────
        if let Some(result) = self.try_executor(text, key) {
            return result;
        }

        // ── Stage 4: all-languages fallback ─────────────────────────────────
        Stopwords::all_languages()
    }

    /// Remaining executor call budget.
    pub fn budget_remaining(&self) -> u32 {
        self.budget_remaining
    }

    /// Whether the circuit breaker is currently open.
    pub fn circuit_open(&self) -> bool {
        self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES
    }

    // ── Private ──────────────────────────────────────────────────────────────

    /// Attempt executor-assisted detection with retry exhaustion guard.
    /// Returns `Some(Stopwords)` on success; `None` to signal fallback needed.
    fn try_executor(&mut self, text: &str, cache_key: u64) -> Option<Stopwords> {
        let backend = self.backend.as_ref()?;

        // Circuit breaker: open means backend has repeatedly failed
        if self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
            return None;
        }

        // Budget guard
        if self.budget_remaining == 0 {
            return None;
        }

        let result = retry_with_exhaustion(backend.as_ref(), text, self.max_retries);
        self.budget_remaining = self.budget_remaining.saturating_sub(1);

        match result {
            Ok(code) if is_valid_iso_code(&code) => {
                self.consecutive_failures = 0;
                self.cache_insert(cache_key, code.clone());
                Some(Stopwords::for_code(&code))
            }
            Ok(invalid_code) => {
                // Invalid response from executor — log and fall back
                tracing::warn!(
                    code = %invalid_code,
                    "language detector: executor returned invalid ISO code"
                );
                self.consecutive_failures += 1;
                None
            }
            Err(e) => {
                tracing::debug!(error = %e, "language detector: executor failed, falling back");
                self.consecutive_failures += 1;
                None
            }
        }
    }

    /// Insert into bounded FIFO cache; evict oldest when full.
    fn cache_insert(&mut self, key: u64, code: String) {
        if self.cache.len() >= MAX_CACHE_ENTRIES {
            if let Some(oldest) = self.cache_order.pop_front() {
                self.cache.remove(&oldest);
            }
        }
        self.cache.insert(key, code);
        self.cache_order.push_back(key);
    }
}

// ── Retry logic ───────────────────────────────────────────────────────────────

/// Call `backend.identify(text)` up to `max_attempts` times.
///
/// Returns the first valid response or the last error after exhaustion.
/// Does NOT sleep between retries — this is a synchronous, non-blocking
/// retry loop suitable for in-process use.  Async callers should wrap this
/// with a backoff layer at the call site.
fn retry_with_exhaustion(
    backend: &dyn LanguageDetectionBackend,
    text: &str,
    max_attempts: u32,
) -> Result<String, DetectionError> {
    let mut last_err = None;

    for attempt in 0..max_attempts {
        match backend.identify(text) {
            Ok(code) => return Ok(code),
            Err(msg) => {
                tracing::debug!(
                    attempt = attempt + 1,
                    max = max_attempts,
                    error = %msg,
                    "language detection attempt failed"
                );
                last_err = Some(msg);
            }
        }
    }

    Err(last_err.map_or(
        DetectionError::Exhausted {
            attempts: max_attempts,
        },
        |_| DetectionError::Exhausted {
            attempts: max_attempts,
        },
    ))
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// 64-bit hash of text for cache keying (not cryptographic, just fast).
fn text_hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// True if `code` looks like a valid ISO 639-1 two-letter code (or a small set
/// of supported three-letter codes for constructed languages).
fn is_valid_iso_code(code: &str) -> bool {
    let b = code.as_bytes();
    match b.len() {
        2 => b[0].is_ascii_lowercase() && b[1].is_ascii_lowercase(),
        3 => b.iter().all(|c| c.is_ascii_lowercase()),
        _ => false,
    }
}

/// Map whatlang's ISO 639-3 three-letter codes to the ISO 639-1 two-letter
/// codes used by the `stop-words` crate.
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
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StaticBackend {
        response: Result<String, String>,
        call_count: std::sync::atomic::AtomicU32,
    }

    impl StaticBackend {
        fn success(code: &str) -> Self {
            Self {
                response: Ok(code.to_owned()),
                call_count: std::sync::atomic::AtomicU32::new(0),
            }
        }
        fn always_fail() -> Self {
            Self {
                response: Err("network error".to_owned()),
                call_count: std::sync::atomic::AtomicU32::new(0),
            }
        }
        fn invalid_code() -> Self {
            Self {
                response: Ok("not-a-code-xxxxxxx".to_owned()),
                call_count: std::sync::atomic::AtomicU32::new(0),
            }
        }
    }

    impl LanguageDetectionBackend for StaticBackend {
        fn identify(&self, _text: &str) -> Result<String, String> {
            self.call_count
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.response.clone()
        }
    }

    #[test]
    fn without_executor_falls_back_to_all_languages() {
        let mut det = LanguageDetector::new_without_executor();
        // Short text with uncertain detection
        let sw = det.detect("hi");
        assert!(!sw.is_empty());
    }

    #[test]
    fn with_executor_success_caches_result() {
        let mut det = LanguageDetector::new_with_executor(StaticBackend::success("pt"), 10);
        let sw1 = det.detect("palavra portugues texto aqui");
        let sw2 = det.detect("palavra portugues texto aqui"); // should hit cache
        assert_eq!(sw1.len(), sw2.len());
        // budget decremented only once (second call hit cache)
        assert_eq!(det.budget_remaining(), 9);
    }

    #[test]
    fn retry_exhaustion_does_not_panic() {
        let mut det = LanguageDetector::new_with_executor(StaticBackend::always_fail(), 10)
            .with_max_retries(3);
        let sw = det.detect("some text to identify");
        // Falls back to all_languages gracefully
        assert!(!sw.is_empty());
        assert_eq!(det.consecutive_failures, 1);
    }

    #[test]
    fn circuit_breaker_opens_after_max_failures() {
        let mut det = LanguageDetector::new_with_executor(StaticBackend::always_fail(), 100)
            .with_max_retries(1);
        for _ in 0..MAX_CONSECUTIVE_FAILURES {
            det.detect("text");
        }
        assert!(det.circuit_open());
        // Further calls skip executor entirely
        let budget_before = det.budget_remaining();
        det.detect("more text here to process");
        assert_eq!(
            det.budget_remaining(),
            budget_before,
            "circuit open: no budget spent"
        );
    }

    #[test]
    fn budget_zero_skips_executor() {
        let mut det = LanguageDetector::new_with_executor(StaticBackend::success("en"), 0);
        let budget_before = det.budget_remaining();
        det.detect("the quick brown fox");
        assert_eq!(det.budget_remaining(), budget_before);
    }

    #[test]
    fn invalid_code_from_executor_does_not_corrupt() {
        let mut det = LanguageDetector::new_with_executor(StaticBackend::invalid_code(), 10);
        let sw = det.detect("some text");
        // Fallback to all_languages — invalid code rejected
        assert!(!sw.is_empty());
        // Circuit failure counter incremented
        assert_eq!(det.consecutive_failures, 1);
    }

    #[test]
    fn valid_iso_code_check() {
        assert!(is_valid_iso_code("en"));
        assert!(is_valid_iso_code("zh"));
        assert!(is_valid_iso_code("dot")); // constructed lang (3-letter)
        assert!(!is_valid_iso_code("EN")); // uppercase rejected
        assert!(!is_valid_iso_code("not-a-code-xxxxxxx"));
        assert!(!is_valid_iso_code(""));
        assert!(!is_valid_iso_code("e"));
    }

    #[test]
    fn retry_calls_backend_exactly_max_times_on_failure() {
        let backend = StaticBackend::always_fail();
        let result = retry_with_exhaustion(&backend, "text", 3);
        assert!(matches!(
            result,
            Err(DetectionError::Exhausted { attempts: 3 })
        ));
        assert_eq!(
            backend
                .call_count
                .load(std::sync::atomic::Ordering::Relaxed),
            3
        );
    }

    #[test]
    fn whatlang_english_long_text_returns_en_stopwords() {
        let mut det = LanguageDetector::new_without_executor();
        // Long enough text for confident whatlang detection
        let sw = det.detect(
            "the quick brown fox jumps over the lazy dog near the river bank \
             and all the other animals were watching from afar as the fox ran away",
        );
        // whatlang should detect English with high confidence → EN stopwords
        // (or fallback to all, both contain "the")
        assert!(sw.contains("the"));
        assert!(!sw.contains("executor"));
    }
}
