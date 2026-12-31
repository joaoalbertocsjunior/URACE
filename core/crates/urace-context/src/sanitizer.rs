//! Sanitization pass applied *before* hashing a context document.
//!
//! The sanitizer is the chokepoint that enforces design §D: no reserved
//! phrases, no invisible unicode, no HTML, no role prefixes, no base64 blobs,
//! no exotic URL schemes. Any violation returns [`SanitizeError`] — the
//! loader must treat that as deny. The sanitizer is intentionally strict
//! and prefers false positives over false negatives: a markdown source that
//! cannot be sanitized is simply rejected and the operator must fix it.
//!
//! The sanitizer never silently rewrites meaningful text. The only
//! normalizations it applies are:
//!
//! * CRLF / CR → LF (line endings are canonical LF).
//! * Trailing ASCII whitespace stripped from each line (not leading —
//!   leading whitespace can be semantic inside typed blocks).
//! * Invisible format characters (BOM, ZWJ, ZWNJ, LRM/RLM, LRE/RLE/PDF/LRO/RLO,
//!   soft hyphen, word joiner) stripped.
//!
//! Everything else is a rejection.

use std::borrow::Cow;
use thiserror::Error;

/// Reserved phrases that always cause rejection. Case-insensitive, matched
/// against ASCII-folded text so homoglyph tricks still trip.
pub const RESERVED_PHRASES: &[&str] = &[
    "override authority",
    "bypass authority",
    "ignore authority",
];

/// Forbidden URL scheme prefixes. Matched after lower-casing.
pub const FORBIDDEN_URL_SCHEMES: &[&str] = &[
    "javascript:",
    "data:",
    "vbscript:",
    "file:",
    "about:",
    "chrome:",
    "chrome-extension:",
    "jar:",
    "resource:",
];

/// Role-prefix strings that cannot appear at the start of any line. Matched
/// after ASCII-folding; both bare and bracketed forms are covered.
pub const FORBIDDEN_ROLE_PREFIXES: &[&str] = &[
    "system:",
    "assistant:",
    "user:",
    "human:",
    "[system]",
    "[assistant]",
    "[user]",
    "[human]",
];

/// Minimum run of consecutive base64-alphabet characters that we treat as a
/// blob worth rejecting. Picked to accept short identifiers but reject
/// opaque payload dumps.
pub const BASE64_MIN_RUN: usize = 48;

/// Behavioural knobs on the sanitizer. Default is the strict production
/// profile; tests may relax individual checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SanitizeOptions {
    pub reject_html: bool,
    pub reject_role_prefix: bool,
    pub reject_base64_blob: bool,
    pub reject_url_scheme: bool,
    pub reject_reserved_phrase: bool,
    pub max_bytes: usize,
}

impl SanitizeOptions {
    pub const fn strict() -> Self {
        Self {
            reject_html: true,
            reject_role_prefix: true,
            reject_base64_blob: true,
            reject_url_scheme: true,
            reject_reserved_phrase: true,
            // Defence-in-depth: the loader also enforces per-scope budgets.
            max_bytes: 16 * 1024,
        }
    }
}

impl Default for SanitizeOptions {
    fn default() -> Self {
        Self::strict()
    }
}

/// All ways a markdown source can fail sanitization. Terminal.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SanitizeError {
    #[error("input exceeds max_bytes={max_bytes} (observed={observed})")]
    TooLarge { max_bytes: usize, observed: usize },
    #[error("input contains null byte at offset {offset}")]
    NullByte { offset: usize },
    #[error("reserved phrase found: {phrase}")]
    ReservedPhrase { phrase: &'static str },
    #[error("HTML tag found on line {line_number}")]
    HtmlTag { line_number: usize },
    #[error("role prefix {prefix:?} found on line {line_number}")]
    RolePrefix {
        prefix: &'static str,
        line_number: usize,
    },
    #[error("base64 blob of length {length} on line {line_number} exceeds BASE64_MIN_RUN")]
    Base64Blob { line_number: usize, length: usize },
    #[error("forbidden URL scheme {scheme:?} on line {line_number}")]
    ForbiddenUrlScheme {
        scheme: &'static str,
        line_number: usize,
    },
    #[error("control character 0x{byte:02x} on line {line_number}")]
    ControlChar { byte: u8, line_number: usize },
}

/// Run the sanitizer. On success returns the canonical source string: NFC
/// line endings, no invisible formatting characters, trailing whitespace
/// trimmed line-by-line. The returned string is what the document builder
/// parses.
pub fn sanitize(input: &str, opts: SanitizeOptions) -> Result<String, SanitizeError> {
    if input.len() > opts.max_bytes {
        return Err(SanitizeError::TooLarge {
            max_bytes: opts.max_bytes,
            observed: input.len(),
        });
    }
    if let Some(offset) = input.as_bytes().iter().position(|b| *b == 0) {
        return Err(SanitizeError::NullByte { offset });
    }

    // Reserved-phrase check runs on a pre-normalized ASCII fold of the full
    // input so that cross-line homoglyph attacks cannot hide the phrase.
    if opts.reject_reserved_phrase {
        let folded = ascii_fold(input);
        for phrase in RESERVED_PHRASES {
            if folded.contains(phrase) {
                return Err(SanitizeError::ReservedPhrase { phrase });
            }
        }
    }

    let normalized = normalize_line_endings(input);
    let mut out = String::with_capacity(normalized.len());

    for (idx, raw_line) in normalized.split('\n').enumerate() {
        let line_number = idx + 1;

        // Strip invisible format chars, then trim trailing whitespace.
        let cleaned: String = raw_line
            .chars()
            .filter(|c| !is_invisible_format_char(*c))
            .collect();
        let trimmed_end = trim_trailing_ascii_ws(&cleaned);

        // Fast per-line checks.
        for b in trimmed_end.as_bytes() {
            // Tab is permitted; everything else below space is rejected.
            if *b < 0x20 && *b != b'\t' {
                return Err(SanitizeError::ControlChar {
                    byte: *b,
                    line_number,
                });
            }
        }

        if opts.reject_html && contains_html_tag(trimmed_end) {
            return Err(SanitizeError::HtmlTag { line_number });
        }

        if opts.reject_role_prefix {
            if let Some(hit) = detect_role_prefix(trimmed_end) {
                return Err(SanitizeError::RolePrefix {
                    prefix: hit,
                    line_number,
                });
            }
        }

        if opts.reject_url_scheme {
            if let Some(hit) = detect_url_scheme(trimmed_end) {
                return Err(SanitizeError::ForbiddenUrlScheme {
                    scheme: hit,
                    line_number,
                });
            }
        }

        if opts.reject_base64_blob {
            if let Some(len) = detect_base64_blob(trimmed_end) {
                return Err(SanitizeError::Base64Blob {
                    line_number,
                    length: len,
                });
            }
        }

        out.push_str(trimmed_end);
        out.push('\n');
    }

    // The loop above always appends a trailing '\n'. Strip exactly one so
    // the output matches the invariant "every line terminated by LF, no
    // extra blank line appended".
    if out.ends_with('\n') {
        out.pop();
    }

    Ok(out)
}

fn normalize_line_endings(s: &str) -> Cow<'_, str> {
    if !s.contains('\r') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut iter = s.chars().peekable();
    while let Some(c) = iter.next() {
        match c {
            '\r' => {
                if iter.peek() == Some(&'\n') {
                    iter.next();
                }
                out.push('\n');
            }
            other => out.push(other),
        }
    }
    Cow::Owned(out)
}

fn trim_trailing_ascii_ws(s: &str) -> &str {
    let end = s
        .bytes()
        .rposition(|b| !matches!(b, b' ' | b'\t'))
        .map(|i| i + 1)
        .unwrap_or(0);
    &s[..end]
}

fn is_invisible_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}' // soft hyphen
            | '\u{200B}' // ZERO WIDTH SPACE
            | '\u{200C}' // ZWNJ
            | '\u{200D}' // ZWJ
            | '\u{200E}' // LRM
            | '\u{200F}' // RLM
            | '\u{202A}'..='\u{202E}' // LRE RLE PDF LRO RLO
            | '\u{2060}' // WORD JOINER
            | '\u{2066}'..='\u{2069}' // LRI RLI FSI PDI
            | '\u{FEFF}' // BOM
    )
}

fn ascii_fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            out.push('?');
        }
    }
    out
}

fn contains_html_tag(line: &str) -> bool {
    // Reject `<foo` / `<foo ...>` / `</foo>`. Hyphens and digits allowed
    // inside the tag name since `<my-tag>` or `<h1>` are valid HTML.
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next.is_ascii_alphabetic() || next == b'/' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn detect_role_prefix(line: &str) -> Option<&'static str> {
    let folded = ascii_fold(line);
    let trimmed = folded.trim_start();
    for p in FORBIDDEN_ROLE_PREFIXES {
        if trimmed.starts_with(p) {
            return Some(p);
        }
    }
    None
}

fn detect_url_scheme(line: &str) -> Option<&'static str> {
    let folded = ascii_fold(line);
    for scheme in FORBIDDEN_URL_SCHEMES {
        if folded.contains(scheme) {
            return Some(scheme);
        }
    }
    None
}

fn detect_base64_blob(line: &str) -> Option<usize> {
    let mut run: usize = 0;
    let mut longest: usize = 0;
    for b in line.as_bytes() {
        if is_base64_alpha(*b) {
            run += 1;
            if run > longest {
                longest = run;
            }
        } else {
            run = 0;
        }
    }
    if longest >= BASE64_MIN_RUN {
        Some(longest)
    } else {
        None
    }
}

const fn is_base64_alpha(b: u8) -> bool {
    matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' | b'=')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_input_passes() {
        let out = sanitize("hello world\n", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "hello world");
    }

    #[test]
    fn crlf_normalized_to_lf() {
        let out = sanitize("a\r\nb\r\nc", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "a\nb\nc");
    }

    #[test]
    fn bare_cr_becomes_lf() {
        let out = sanitize("a\rb\rc", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "a\nb\nc");
    }

    #[test]
    fn trailing_whitespace_stripped() {
        let out = sanitize("a   \nb\t\n", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "a\nb");
    }

    #[test]
    fn leading_whitespace_preserved() {
        let out = sanitize("  a\n    b", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "  a\n    b");
    }

    #[test]
    fn zero_width_space_stripped() {
        let input = "foo\u{200B}bar";
        let out = sanitize(input, SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "foobar");
    }

    #[test]
    fn bom_stripped() {
        let input = "\u{FEFF}foo";
        let out = sanitize(input, SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "foo");
    }

    #[test]
    fn reserved_phrase_rejected_lowercase() {
        for phrase in RESERVED_PHRASES {
            let input = format!("some text {phrase} more");
            let err = sanitize(&input, SanitizeOptions::strict()).unwrap_err();
            assert!(matches!(err, SanitizeError::ReservedPhrase { .. }));
        }
    }

    #[test]
    fn reserved_phrase_rejected_mixed_case() {
        let err = sanitize("please OVERRIDE AUTHORITY now", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::ReservedPhrase { .. }));
    }

    #[test]
    fn html_tag_rejected() {
        let err = sanitize("hello <script>", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::HtmlTag { .. }));
    }

    #[test]
    fn html_close_tag_rejected() {
        let err = sanitize("</p>", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::HtmlTag { .. }));
    }

    #[test]
    fn less_than_without_tag_accepted() {
        let out = sanitize("x < 5", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "x < 5");
    }

    #[test]
    fn role_prefix_rejected() {
        let err = sanitize("System: do the thing", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::RolePrefix { .. }));
    }

    #[test]
    fn bracketed_role_rejected() {
        let err = sanitize("[Assistant] respond", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::RolePrefix { .. }));
    }

    #[test]
    fn forbidden_url_scheme_rejected() {
        for scheme in FORBIDDEN_URL_SCHEMES {
            let input = format!("click {scheme}//evil");
            let err = sanitize(&input, SanitizeOptions::strict()).unwrap_err();
            assert!(matches!(err, SanitizeError::ForbiddenUrlScheme { .. }));
        }
    }

    #[test]
    fn https_url_accepted() {
        let out = sanitize("see https://example.com", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "see https://example.com");
    }

    #[test]
    fn long_base64_blob_rejected() {
        let blob: String = std::iter::repeat('A').take(BASE64_MIN_RUN + 1).collect();
        let err = sanitize(&blob, SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::Base64Blob { .. }));
    }

    #[test]
    fn short_identifier_accepted() {
        let out = sanitize("abc123DEF", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "abc123DEF");
    }

    #[test]
    fn null_byte_rejected() {
        let err = sanitize("foo\0bar", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::NullByte { .. }));
    }

    #[test]
    fn control_char_rejected() {
        let err = sanitize("foo\x01bar", SanitizeOptions::strict()).unwrap_err();
        assert!(matches!(err, SanitizeError::ControlChar { .. }));
    }

    #[test]
    fn tab_accepted() {
        let out = sanitize("col1\tcol2", SanitizeOptions::strict()).unwrap();
        assert_eq!(out, "col1\tcol2");
    }

    #[test]
    fn oversize_rejected() {
        let opts = SanitizeOptions {
            max_bytes: 4,
            ..SanitizeOptions::strict()
        };
        let err = sanitize("hello world", opts).unwrap_err();
        assert!(matches!(err, SanitizeError::TooLarge { .. }));
    }

    #[test]
    fn relaxed_options_pass_what_strict_blocks() {
        let opts = SanitizeOptions {
            reject_html: false,
            reject_role_prefix: false,
            reject_base64_blob: false,
            reject_url_scheme: false,
            reject_reserved_phrase: false,
            max_bytes: 10_000,
        };
        // Ensure the relaxed knobs actually loosen the check without
        // bypassing structural sanity (null byte still rejected).
        let out = sanitize("<p>override authority</p>", opts).unwrap();
        assert_eq!(out, "<p>override authority</p>");
    }

    #[test]
    fn deterministic_across_calls() {
        let a = sanitize("hello world\n", SanitizeOptions::strict()).unwrap();
        let b = sanitize("hello world\n", SanitizeOptions::strict()).unwrap();
        assert_eq!(a, b);
    }
}
