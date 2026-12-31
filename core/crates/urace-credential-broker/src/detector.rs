//! Credential detector for freeform-prompt inputs.
//!
//! Scans a prompt payload for known credential patterns (API keys, OAuth
//! bearers, SSH / PEM private key headers, JWTs, Slack tokens). Returns byte
//! spans + a classified variant. The intake pipeline uses this to redact the
//! prompt before the audit journal sees it and to hand each detected span to
//! the broker for sealed storage.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectedSpan {
    OpenAiOrAnthropicKey,
    AwsAccessKeyId,
    GithubPat,
    BearerToken,
    PemPrivateKey,
    Jwt,
    SlackToken,
    HighEntropyHex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectorHit {
    pub variant: DetectedSpan,
    pub start: usize,
    pub end: usize,
    /// sha256(prompt[start..end]) — never the plaintext.
    pub fingerprint_hex: String,
}

/// Build-once, reuse-many detector.
pub struct CredentialDetector {
    patterns: Vec<(DetectedSpan, regex::Regex)>,
}

impl Default for CredentialDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl CredentialDetector {
    pub fn new() -> Self {
        let raw: &[(DetectedSpan, &str)] = &[
            (
                DetectedSpan::OpenAiOrAnthropicKey,
                r"sk-[A-Za-z0-9_\-]{20,}",
            ),
            (DetectedSpan::AwsAccessKeyId, r"AKIA[0-9A-Z]{16}"),
            (
                DetectedSpan::GithubPat,
                r"gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{20,}",
            ),
            (
                DetectedSpan::BearerToken,
                r"Bearer\s+[A-Za-z0-9._\-]{20,}",
            ),
            (
                DetectedSpan::PemPrivateKey,
                r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----",
            ),
            (
                DetectedSpan::Jwt,
                r"eyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
            ),
            (
                DetectedSpan::SlackToken,
                r"xox[baprs]-[A-Za-z0-9\-]{10,}",
            ),
            (DetectedSpan::HighEntropyHex, r"[0-9a-f]{40,}"),
        ];
        let patterns = raw
            .iter()
            .map(|(variant, pat)| {
                let rx =
                    regex::Regex::new(pat).expect("detector pattern must compile at build time");
                (*variant, rx)
            })
            .collect();
        Self { patterns }
    }

    /// Scan `prompt`. Returns hits in start-offset order with duplicates removed
    /// by (start, end) pair. Overlapping hits are retained — the redactor
    /// collapses them downstream.
    pub fn scan(&self, prompt: &str) -> Vec<DetectorHit> {
        let mut hits: Vec<DetectorHit> = Vec::new();
        for (variant, rx) in &self.patterns {
            for m in rx.find_iter(prompt) {
                let mut hash = Sha256::new();
                hash.update(m.as_str().as_bytes());
                hits.push(DetectorHit {
                    variant: *variant,
                    start: m.start(),
                    end: m.end(),
                    fingerprint_hex: hex::encode(hash.finalize()),
                });
            }
        }
        hits.sort_by_key(|h| (h.start, h.end));
        hits.dedup_by(|a, b| a.start == b.start && a.end == b.end);
        hits
    }

    /// Redact every detected span in `prompt` with `replacement`. Byte-identical
    /// output for the same input (deterministic).
    pub fn redact(&self, prompt: &str, replacement: &str) -> (String, Vec<DetectorHit>) {
        let hits = self.scan(prompt);
        if hits.is_empty() {
            return (prompt.to_owned(), hits);
        }
        let mut out = String::with_capacity(prompt.len());
        let mut cursor = 0usize;
        // Collapse overlapping spans.
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for h in &hits {
            if let Some(last) = merged.last_mut() {
                if h.start <= last.1 {
                    last.1 = last.1.max(h.end);
                    continue;
                }
            }
            merged.push((h.start, h.end));
        }
        for (s, e) in merged {
            out.push_str(&prompt[cursor..s]);
            out.push_str(replacement);
            cursor = e;
        }
        out.push_str(&prompt[cursor..]);
        (out, hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_openai_key() {
        let d = CredentialDetector::new();
        let hits = d.scan("before sk-abcdefghij0123456789ZZZZ after");
        assert!(hits.iter().any(|h| h.variant == DetectedSpan::OpenAiOrAnthropicKey));
    }

    #[test]
    fn detects_aws_access_key_id() {
        let d = CredentialDetector::new();
        let hits = d.scan("key: AKIAIOSFODNN7EXAMPLE end");
        assert!(hits.iter().any(|h| h.variant == DetectedSpan::AwsAccessKeyId));
    }

    #[test]
    fn detects_bearer_token() {
        let d = CredentialDetector::new();
        let hits = d.scan("Authorization: Bearer abcdefghij_1234567890xyz.ABC");
        assert!(hits.iter().any(|h| h.variant == DetectedSpan::BearerToken));
    }

    #[test]
    fn detects_pem_private_key() {
        let d = CredentialDetector::new();
        let hits = d.scan("-----BEGIN OPENSSH PRIVATE KEY-----\n...");
        assert!(hits.iter().any(|h| h.variant == DetectedSpan::PemPrivateKey));
    }

    #[test]
    fn detects_jwt() {
        let d = CredentialDetector::new();
        let hits = d.scan("token=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1cmFjZSJ9.sig-sig-sig-sig");
        assert!(hits.iter().any(|h| h.variant == DetectedSpan::Jwt));
    }

    #[test]
    fn clean_prompt_yields_no_hits() {
        let d = CredentialDetector::new();
        let hits = d.scan("please summarize the paper on URACE economics");
        assert!(hits.is_empty(), "unexpected hits: {hits:?}");
    }

    #[test]
    fn redact_replaces_all_spans_deterministically() {
        let d = CredentialDetector::new();
        let input = "a sk-abcdefghij0123456789ZZZZ b AKIAIOSFODNN7EXAMPLE c";
        let (red1, h1) = d.redact(input, "[REDACTED]");
        let (red2, h2) = d.redact(input, "[REDACTED]");
        assert_eq!(red1, red2);
        assert_eq!(h1, h2);
        assert!(!red1.contains("sk-abc"));
        assert!(!red1.contains("AKIA"));
        assert!(red1.contains("[REDACTED]"));
    }

    #[test]
    fn fingerprint_hides_plaintext() {
        let d = CredentialDetector::new();
        let hits = d.scan("sk-abcdefghij0123456789ZZZZ");
        assert_eq!(hits[0].fingerprint_hex.len(), 64);
        assert!(!hits[0].fingerprint_hex.contains("sk-"));
    }
}
