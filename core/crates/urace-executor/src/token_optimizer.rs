//! Token budget optimizer — trim prompts to reduce LLM cost.
//!
//! # Savings impact
//! Compressed prompts mean fewer input tokens, directly reducing the per-call
//! cost. This is the third layer of the compound savings stack.
//!
//! # Operations
//! - `estimate_tokens` — rough token count at ~4 chars/token.
//! - `truncate_to_budget` — hard-trim text to stay within a token budget.
//! - `compress_whitespace` — collapse redundant whitespace (spaces, newlines,
//!   tabs) to reduce token count without altering semantics.

/// Rough chars-per-token ratio used by Claude models.
const CHARS_PER_TOKEN: u64 = 4;

/// Estimate the number of tokens for `text` using the 4-chars-per-token rule.
///
/// This is an intentional over-estimate (actual tokenisation may differ),
/// which makes it safe to use as a conservative budget check.
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    chars.div_ceil(CHARS_PER_TOKEN)
}

/// Truncate `text` so that `estimate_tokens(result) ≤ max_tokens`.
///
/// Truncation happens at a character boundary — no partial multi-byte characters.
/// A trailing `"…[truncated]"` marker is appended when the text was shortened.
pub fn truncate_to_budget(text: &str, max_tokens: u64) -> String {
    let max_chars = (max_tokens * CHARS_PER_TOKEN) as usize;
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }

    // Find the byte offset corresponding to max_chars characters.
    let truncation_marker = "…[truncated]";
    // Leave room for the marker.
    let marker_chars = truncation_marker.chars().count();
    let content_chars = max_chars.saturating_sub(marker_chars);

    let byte_offset = text
        .char_indices()
        .nth(content_chars)
        .map(|(i, _)| i)
        .unwrap_or(text.len());

    format!("{}{}", &text[..byte_offset], truncation_marker)
}

/// Collapse runs of whitespace (spaces, tabs, newlines) in `text`.
///
/// - Multiple consecutive spaces → single space.
/// - Multiple consecutive newlines → single newline.
/// - Leading/trailing whitespace is trimmed.
///
/// This reduces token count for prompts with excessive blank lines or
/// indentation without changing semantic content.
pub fn compress_whitespace(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last_was_newline = false;
    let mut last_was_space = false;

    for ch in text.chars() {
        match ch {
            '\n' | '\r' => {
                if !last_was_newline {
                    result.push('\n');
                }
                last_was_newline = true;
                last_was_space = false;
            }
            ' ' | '\t' => {
                if !last_was_space && !last_was_newline {
                    result.push(' ');
                }
                last_was_space = true;
            }
            other => {
                result.push(other);
                last_was_newline = false;
                last_was_space = false;
            }
        }
    }

    // Trim leading and trailing whitespace.
    result.trim().to_owned()
}

/// Percentage of tokens saved by `compress_whitespace` relative to the original.
///
/// Returns a value in `[0.0, 100.0]`.
pub fn whitespace_savings_pct(original: &str, compressed: &str) -> f64 {
    let orig_tokens = estimate_tokens(original) as f64;
    if orig_tokens == 0.0 {
        return 0.0;
    }
    let compressed_tokens = estimate_tokens(compressed) as f64;
    ((orig_tokens - compressed_tokens) / orig_tokens * 100.0).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_basic() {
        // 4 chars = 1 token (ceiling).
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2); // 5 chars → ceil(5/4)=2
        assert_eq!(estimate_tokens(""), 0);
    }

    #[test]
    fn estimate_tokens_longer() {
        let s = "a".repeat(100);
        assert_eq!(estimate_tokens(&s), 25); // 100/4 = 25
    }

    #[test]
    fn truncate_no_op_when_within_budget() {
        let text = "short text";
        let result = truncate_to_budget(text, 1000);
        assert_eq!(result, text);
    }

    #[test]
    fn truncate_adds_marker() {
        let long = "a".repeat(200); // 200 chars = 50 tokens
        let result = truncate_to_budget(&long, 10); // 10 tokens = 40 chars
        assert!(
            result.ends_with("…[truncated]"),
            "marker not found in: {result}"
        );
        assert!(estimate_tokens(&result) <= 11); // slight overhead for marker
    }

    #[test]
    fn compress_whitespace_collapses_spaces() {
        let input = "hello   world";
        assert_eq!(compress_whitespace(input), "hello world");
    }

    #[test]
    fn compress_whitespace_collapses_newlines() {
        let input = "line1\n\n\nline2";
        assert_eq!(compress_whitespace(input), "line1\nline2");
    }

    #[test]
    fn compress_whitespace_trims() {
        let input = "  hello  ";
        assert_eq!(compress_whitespace(input), "hello");
    }

    #[test]
    fn compress_whitespace_mixed() {
        let input = "  word1   word2\n\n\nword3\t  word4  ";
        let compressed = compress_whitespace(input);
        assert_eq!(compressed, "word1 word2\nword3 word4");
    }

    #[test]
    fn whitespace_savings_pct_zero_for_already_compressed() {
        let text = "hello world";
        let pct = whitespace_savings_pct(text, text);
        assert_eq!(pct, 0.0);
    }

    #[test]
    fn whitespace_savings_pct_positive_for_padded() {
        let orig = "word1    word2    word3";
        let comp = compress_whitespace(orig);
        let pct = whitespace_savings_pct(orig, &comp);
        assert!(pct > 0.0, "expected positive savings, got {pct}");
    }
}
